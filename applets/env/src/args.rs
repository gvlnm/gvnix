use crate::upstream;
use gvnix_applet_api::getopt::{LongMatch, OptTable, ValueKind};
use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2). Start `command()` from upstream `uu_app()` (08 §1.1):
//   NAME=VALUE… — set variables
//   -i, --ignore-environment —
//   -u, --unset=NAME —
//   -0, --null —
//   -C, --chdir=DIR —
//   -S, --split-string=S — for shebang lines
//   COMMAND [ARG]… — gvnix applet → `ctx.run_applet`; otherwise → `ctx.spawn_external`
//
// GNU's optstring is `"+iu:0vC:S:"` (coreutils 9.4 `src/env.c`): the leading `+` stops
// option parsing at the first operand, so `env A=1 -i printenv A` runs the command `-i`
// (measured: `env: ‘-i’: No such file or directory`, exit 127). `trailing_var_arg` on the
// command and on the operand models it (04 §2). `-a`, `-h` and `-V` are no options of this
// GNU version (measured: `invalid option`), so they are not declared.
//
// Long options are declared in GNU's `long_options` order, which is the order of its
// `--help` output, because the core lists glibc's ambiguity candidates in declaration
// order (measured: `env --i` → `possibilities: ‘--ignore-environment’ ‘--ignore-signal’`).
//
// No value comes from clap. `-S` splices the words it splits into the argument list and
// restarts option processing there, which neither clap nor the core's one-pass getopt
// model can express: `env -S 'echo a' -S 'b'` runs `echo` with the arguments `a` and `-S b`
// (measured), and `env -S '-i true'` takes `-i` as an option. `scan` below replays
// `ctx.args` with that splice; for everything else it answers as the core's model does
// (04 §2), so the messages are glibc's and GNU's.

/// The ids are upstream's (`src/uu/env/src/env.rs`, `mod options`), except `HELP`/
/// `VERSION`, which the core recognises as glibc's option-loop exit points (04 §2).
mod options {
    pub const IGNORE_ENVIRONMENT: &str = "ignore-environment";
    pub const NULL: &str = "null";
    pub const UNSET: &str = "unset";
    pub const CHDIR: &str = "chdir";
    pub const SPLIT_STRING: &str = "split-string";
    pub const BLOCK_SIGNAL: &str = "block-signal";
    pub const DEFAULT_SIGNAL: &str = "default-signal";
    pub const IGNORE_SIGNAL: &str = "ignore-signal";
    pub const LIST_SIGNAL_HANDLING: &str = "list-signal-handling";
    pub const DEBUG: &str = "debug";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
    pub const OPERANDS: &str = "operands";
}

/// Out of scope for the pilot (spec card §3): listed in `--help`, refused by `parse`.
const UNSUPPORTED: [&str; 5] = [
    options::BLOCK_SIGNAL,
    options::DEFAULT_SIGNAL,
    options::IGNORE_SIGNAL,
    options::LIST_SIGNAL_HANDLING,
    options::DEBUG,
];

/// `--help`/`--version`: glibc prints from inside the option loop and exits, so it wins
/// over anything after it and loses only to an error before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

#[derive(Clone, Debug)]
pub struct EnvArgs {
    /// `-i`, and a first operand of `-` (`env.c`: "A mere - implies -i").
    pub ignore_env: bool,
    /// `-0`: NUL, not newline, between the printed entries.
    pub null: bool,
    /// `-u NAME`, in the order given.
    pub unset: Vec<OsString>,
    /// `-C DIR`.
    pub chdir: Option<OsString>,
    /// `NAME=VALUE`, in the order given, split at the first `=`. An empty name is kept:
    /// GNU's `putenv` accepts `=a`, and `env -i =a` prints it (measured).
    pub sets: Vec<(OsString, OsString)>,
    /// `COMMAND [ARG]…`; empty when the environment is what gets printed.
    pub command: Vec<OsString>,
    pub display: Option<Display>,
}

fn flag(id: &'static str, short: char, help: &'static str) -> Arg {
    Arg::new(id)
        .short(short)
        .long(id)
        .action(ArgAction::SetTrue)
        .help(help)
}

/// A signal option of GNU's table — `--block-signal[=SIG]`: an optional value, and glibc
/// takes an optional value only when it is attached with `=`.
fn signal_opt(id: &'static str, help: &'static str) -> Arg {
    Arg::new(id)
        .long(id)
        .value_name("SIG")
        .num_args(0..=1)
        .require_equals(true)
        .default_missing_value("")
        .action(ArgAction::Append)
        .value_parser(value_parser!(OsString))
        .help(help)
}

pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("env")
        .override_usage("env [OPTION]... [-] [NAME=VALUE]... [COMMAND [ARG]...]")
        .about("Set each NAME to VALUE in the environment and run COMMAND.")
        .before_help("Mandatory arguments to long options are mandatory for short options too.")
        // GNU's layout: usage, summary, options, notes. clap's default puts the summary first.
        .help_template(
            "{usage-heading} {usage}\n\n{before-help}{about-with-newline}\n{options}\n{after-help}",
        )
        .disable_help_flag(true)
        .disable_version_flag(true)
        .args_override_self(true)
        .infer_long_args(true)
        .trailing_var_arg(true)
        .arg(flag(
            IGNORE_ENVIRONMENT,
            'i',
            "start with an empty environment",
        ))
        .arg(flag(
            NULL,
            '0',
            "end each output line with NUL, not newline",
        ))
        .arg(
            Arg::new(UNSET)
                .short('u')
                .long(UNSET)
                .value_name("NAME")
                .action(ArgAction::Append)
                .allow_hyphen_values(true) // glibc takes `-i` as `-u`'s value (04 §2)
                .value_parser(value_parser!(OsString))
                .help("remove variable from the environment"),
        )
        .arg(
            Arg::new(CHDIR)
                .short('C') // GNU env compatibility
                .long(CHDIR)
                .value_name("DIR")
                .action(ArgAction::Set)
                .allow_hyphen_values(true) // glibc takes `-x` as `-C`'s value (04 §2)
                .value_parser(value_parser!(OsString))
                .help("change working directory to DIR"),
        )
        .arg(
            Arg::new(SPLIT_STRING)
                .short('S')
                .long(SPLIT_STRING)
                .value_name("S")
                .action(ArgAction::Set)
                .allow_hyphen_values(true) // `-S '-i true'` splits an option word (04 §2)
                .value_parser(value_parser!(OsString))
                // The splitting is done by `scan`, not by clap; this entry is what makes
                // `--help` list the option and what the core's getopt model validates.
                .help(
                    "process and split S into separate arguments;\n\
                       used to pass multiple arguments on shebang lines",
                ),
        )
        .arg(signal_opt(
            BLOCK_SIGNAL,
            "block delivery of SIG signal(s) to COMMAND",
        ))
        .arg(signal_opt(
            DEFAULT_SIGNAL,
            "reset handling of SIG signal(s) to the default",
        ))
        .arg(signal_opt(
            IGNORE_SIGNAL,
            "set handling of SIG signal(s) to do nothing",
        ))
        .arg(
            Arg::new(LIST_SIGNAL_HANDLING)
                .long(LIST_SIGNAL_HANDLING)
                .action(ArgAction::SetTrue)
                .help("list non default signal handling to stderr"),
        )
        .arg(flag(
            DEBUG,
            'v',
            "print verbose information for each processing step",
        ))
        .arg(
            Arg::new(HELP)
                .long(HELP)
                .action(ArgAction::SetTrue)
                .help("display this help and exit"),
        )
        .arg(
            Arg::new(VERSION)
                .long(VERSION)
                .action(ArgAction::SetTrue)
                .help("output version information and exit"),
        )
        .arg(
            Arg::new(OPERANDS)
                .num_args(0..)
                .action(ArgAction::Append)
                .value_parser(value_parser!(OsString))
                .trailing_var_arg(true),
        )
        .after_help(
            "A mere - implies -i.  If no COMMAND, print the resulting environment.\n\n\
             SIG may be a signal name like 'PIPE', or a signal number like '13'.\n\
             Without SIG, all known signals are included.  Multiple signals can be\n\
             comma-separated.  An empty SIG argument is a no-op.\n\n\
             Exit status:\n\
             \x20 125  if the env command itself fails\n\
             \x20 126  if COMMAND is found but cannot be invoked\n\
             \x20 127  if COMMAND cannot be found\n\
             \x20 -    the exit status of COMMAND otherwise",
        )
}

/// The text of `env --help` (stdout, exit 0). G11 asks for every in-scope option to be
/// listed; the wording is GNU's (`env --help` of coreutils 9.4).
pub fn help_text() -> String {
    let mut t = command().render_help().to_string();
    if !t.ends_with('\n') {
        t.push('\n');
    }
    t
}

pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Env as gvnix_applet_api::AppletImpl>::META)
}

/// How the option loop stopped.
#[derive(Clone, Debug)]
enum Stop {
    /// A glibc option error, or one of GNU's own usage errors: `<prog>: <message>`, the
    /// `Try 'env --help'` line, exit 125 (`usage (EXIT_CANCELED)`).
    Usage(String),
    /// A `die()` of `env.c` that is not a usage error — every `-S` refusal: `<prog>:
    /// <message>`, exit 125, no `Try` line (measured).
    Fatal(String),
}

/// Everything `env.c`'s option loop collects.
#[derive(Clone, Debug)]
struct Scan {
    ignore_env: bool,
    null: bool,
    unset: Vec<OsString>,
    chdir: Option<OsString>,
    /// The `NAME=VALUE` operands, in the order given.
    sets: Vec<(OsString, OsString)>,
    /// The operands, in the order given: `NAME=VALUE…`, then `COMMAND [ARG]…`.
    operands: Vec<OsString>,
    command: Vec<OsString>,
    display: Option<Display>,
    stopped: Option<Stop>,
    /// The first out-of-scope flag of spec card §3 that came by, and the answer to give if
    /// nothing structural fails first. `env.c` accepts `-v` and `--block-signal`, so its
    /// option loop carries on past them and can still die on a later argument — measured
    /// `env -v ` prints `invalid option -- ' '` and the shebang note, where a refusal of
    /// `-v` would have stopped the loop. The refusal is therefore deferred for every one of
    /// the six spellings, short and long, and glibc's error wins over it. `parse()` answers
    /// it after everything `env.c` does between its option loop and the exec.
    refused: Option<String>,
}

impl Scan {
    fn new() -> Scan {
        Scan {
            ignore_env: false,
            null: false,
            unset: Vec::new(),
            chdir: None,
            sets: Vec::new(),
            operands: Vec::new(),
            command: Vec::new(),
            display: None,
            stopped: None,
            refused: None,
        }
    }

    /// Records an out-of-scope flag; the loop carries on, as `env.c`'s does (see
    /// `Scan::refused`).
    fn refuse(&mut self, flag: &str) {
        if self.refused.is_none() {
            self.refused = Some(UsageError::unsupported(flag).message);
        }
    }

    /// Records how the loop ended; always false, so every option arm can `return`.
    fn stop(&mut self, s: Stop) -> bool {
        self.stopped = Some(s);
        false
    }
}

/// The value of an option that took one, and the index of the argument the `-S` splice
/// replaces: the argument itself for `-Sx`, `--split-string=x` and a cluster, and the
/// following argument for `-S x` and `--split-string x`. Either way it is the last argument
/// the option consumed.
#[derive(Clone, Debug, Default)]
struct Value {
    bytes: Vec<u8>,
    slot: usize,
}

// upstream: src/uu/env/src/env.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 — `uumain`'s
// option loop, `make_options`, `parse_name_value_opt` and `parse_program_opt`, adapted to
// the core's getopt model (04 §2) and corrected to the reference where upstream differs
// (UPSTREAM.md, "Upstream bugs found"). Two corrections are visible here:
//
//  * a lone `-` implies `-i` only as the **first** operand, which is where GNU's usage line
//    puts it (`env [OPTION]... [-] [NAME=VALUE]... [COMMAND [ARG]...]`). Upstream accepts it
//    anywhere in that region. Measured: `env A=1 -` → `env: ‘-’: No such file or directory`,
//    exit 127.
//  * the option loop restarts at the first word a `-S` split produced, so those words are
//    options and operands like the ones typed (`env -S '-i true'` is `env -i true`).
fn scan(args: &[OsString], table: &OptTable, lookup: &dyn Fn(&OsStr) -> Option<OsString>) -> Scan {
    let mut s = Scan::new();
    // `env.c` rewrites `argv` in place; this is that vector.
    let mut work: Vec<OsString> = args.to_vec();
    let mut i = 0;
    // glibc's `+`: option processing ends at the first operand, and at `--`. A lone `-` is
    // no option, so it ends it too, and `env.c` then reads it as the `-` of the usage line.
    let mut end_of_options = false;
    while i < work.len() {
        let tok = work[i].clone();
        i += 1;
        let b = tok.as_encoded_bytes().to_vec();
        if end_of_options || b == b"-" || !b.starts_with(b"-") {
            // glibc's `+`: no permutation, so this operand and every argument after it are
            // data — `-i` among them (measured: `env A=1 -i true` runs the command `-i`).
            end_of_options = true;
            s.operands.push(tok);
            continue;
        }
        if b == b"--" {
            end_of_options = true;
            continue;
        }
        if b.starts_with(b"--") {
            if !long_option(&mut s, table, &b, &b[2..], &mut work, &mut i, lookup) {
                return s;
            }
            continue;
        }
        // A cluster of short options: `-i0`, `-uNAME`, `-Sx y`.
        let mut k = 0;
        while k + 1 < b.len() {
            let c = b[k + 1];
            let ch = c as char;
            if c == b'-' {
                // `env.c`'s optstring has no `-`; glibc reads a `--…` long option only at
                // the start of an argument, so `-i-` is an invalid option.
                s.stop(Stop::Usage(format!(
                    "invalid option -- '{}'",
                    bytes_to_message(&[c])
                )));
                return s;
            }
            let mut takes_value = true;
            let val = match table.short(ch) {
                None => {
                    s.stop(Stop::Usage(format!(
                        "invalid option -- '{}'",
                        bytes_to_message(&[c])
                    )));
                    return s;
                }
                Some(ValueKind::None) => {
                    takes_value = false;
                    None
                }
                Some(ValueKind::Required | ValueKind::Optional) => {
                    if k + 2 < b.len() {
                        // the rest of the cluster is the value, `-uNAME` or `-Sx y`
                        Some(Value {
                            bytes: b[k + 2..].to_vec(),
                            slot: i - 1,
                        })
                    } else if i < work.len() {
                        let bytes = work[i].as_encoded_bytes().to_vec();
                        i += 1;
                        Some(Value { bytes, slot: i - 1 })
                    } else {
                        s.stop(Stop::Usage(format!(
                            "option requires an argument -- '{ch}'"
                        )));
                        return s;
                    }
                }
            };
            if !apply_short(&mut s, ch, val, &mut work, &mut i, lookup) {
                return s;
            }
            if takes_value {
                break; // glibc: the value ran to the end of the cluster
            }
            k += 1;
        }
    }
    split_operands(&mut s);
    s
}

/// glibc's long-option answer for the token `tok`; `long` is what follows the `--`.
fn long_option(
    s: &mut Scan,
    table: &OptTable,
    tok: &[u8],
    long: &[u8],
    work: &mut Vec<OsString>,
    i: &mut usize,
    lookup: &dyn Fn(&OsStr) -> Option<OsString>,
) -> bool {
    use options::*;
    // glibc's wording quotes the argument as typed; an option's text is ASCII, and a
    // non-UTF-8 argument is refused here too (NOTES.md).
    let text = bytes_to_message(tok);
    let (name, inline) = match long.iter().position(|c| *c == b'=') {
        Some(p) => (&long[..p], Some(&long[p + 1..])),
        None => (long, None),
    };
    let key = bytes_to_message(name);
    let (full, kind) = match table.lookup_long(&key) {
        LongMatch::Found(full, kind) => (full, kind),
        LongMatch::Ambiguous(c) => {
            let list: Vec<String> = c.iter().map(|n| format!("'--{n}'")).collect();
            return s.stop(Stop::Usage(format!(
                "option '{text}' is ambiguous; possibilities: {}",
                list.join(" ")
            )));
        }
        LongMatch::None => return s.stop(Stop::Usage(format!("unrecognized option '{text}'"))),
    };
    let val: Option<Value> = match (kind, inline) {
        (ValueKind::None, Some(_)) => {
            return s.stop(Stop::Usage(format!(
                "option '--{full}' doesn't allow an argument"
            )));
        }
        (ValueKind::None, None) => None,
        (ValueKind::Required | ValueKind::Optional, Some(v)) => Some(Value {
            bytes: v.to_vec(),
            slot: *i - 1,
        }),
        (ValueKind::Required, None) => {
            if *i >= work.len() {
                return s.stop(Stop::Usage(format!(
                    "option '--{full}' requires an argument"
                )));
            }
            let bytes = work[*i].as_encoded_bytes().to_vec();
            *i += 1;
            Some(Value {
                bytes,
                slot: *i - 1,
            })
        }
        // glibc takes an optional value only when it is attached (`--block-signal=PIPE`).
        (ValueKind::Optional, None) => Some(Value {
            bytes: Vec::new(),
            slot: *i - 1,
        }),
    };
    if UNSUPPORTED.contains(&full.as_str()) {
        // Deferred, exactly as `-v` is: `env.c`'s loop takes these options and carries on,
        // so `env --block-signal --help` prints the help and `env --block-signal -u A=B
        // true` answers `cannot unset ‘A=B’`. Measured; see `Scan::refused`.
        s.refuse(&format!("--{full}"));
        return true;
    }
    match full.as_str() {
        IGNORE_ENVIRONMENT => s.ignore_env = true,
        NULL => s.null = true,
        UNSET => s.unset.push(crate::platform::os_from_bytes(
            &val.unwrap_or_default().bytes,
        )),
        CHDIR => {
            s.chdir = Some(crate::platform::os_from_bytes(
                &val.unwrap_or_default().bytes,
            ))
        }
        SPLIT_STRING => {
            let v = val.unwrap_or_default();
            return splice(s, &v.bytes, v.slot, lookup, work, i);
        }
        HELP => {
            s.display = Some(Display::Help);
            return false;
        }
        VERSION => {
            s.display = Some(Display::Version);
            return false;
        }
        _ => {}
    }
    true
}

/// A short option reached in a cluster or on its own; `val` is its value, if it takes one.
fn apply_short(
    s: &mut Scan,
    c: char,
    val: Option<Value>,
    work: &mut Vec<OsString>,
    i: &mut usize,
    lookup: &dyn Fn(&OsStr) -> Option<OsString>,
) -> bool {
    if c == 'v' {
        s.refuse("-v");
        return true;
    }
    match c {
        'i' => s.ignore_env = true,
        '0' => s.null = true,
        'u' => s.unset.push(crate::platform::os_from_bytes(
            &val.unwrap_or_default().bytes,
        )),
        'C' => {
            s.chdir = Some(crate::platform::os_from_bytes(
                &val.unwrap_or_default().bytes,
            ))
        }
        'S' => {
            let v = val.unwrap_or_default();
            return splice(s, &v.bytes, v.slot, lookup, work, i);
        }
        _ => {}
    }
    true
}

/// `env.c`'s splice: the words a `-S` string produced take the place of the argument that
/// carried it, and the loop restarts at the first of them.
fn splice(
    s: &mut Scan,
    value: &[u8],
    slot: usize,
    lookup: &dyn Fn(&OsStr) -> Option<OsString>,
    work: &mut Vec<OsString>,
    i: &mut usize,
) -> bool {
    let words = match upstream::split(value, lookup) {
        Ok(w) => w,
        Err(e) => return s.stop(Stop::Fatal(bytes_to_message(&e.message(value)))),
    };
    let words: Vec<OsString> = words
        .iter()
        .map(|w| crate::platform::os_from_bytes(w))
        .collect();
    work.splice(slot..slot + 1, words);
    *i = slot;
    true
}

/// `env.c`'s operand loop: `NAME=VALUE` up to the first operand without an `=`, which is
/// the command; every operand after it is the command's argument, whatever it looks like
/// (`env A=1 printenv A=1` asks `printenv` for the argument `A=1`).
fn split_operands(s: &mut Scan) {
    let mut it = std::mem::take(&mut s.operands).into_iter();
    let mut first = true;
    for o in it.by_ref() {
        if first && o == "-" {
            // "A mere - implies -i", and only in the place the usage line shows it
            // (measured: `env A=1 -` takes `-` as the command).
            s.ignore_env = true;
            first = false;
            continue;
        }
        first = false;
        if let Some(pair) = split_assignment(&o) {
            s.sets.push(pair);
            continue;
        }
        // the first operand with no `=` is the command, and every argument after it belongs
        // to that command, whatever it looks like
        s.command.push(o);
        s.command.extend(it);
        return;
    }
}

/// The `NAME` and `VALUE` of a `NAME=VALUE` operand, split at the first `=`. GNU's
/// `putenv` accepts an empty name (`env -i =a` prints `=a`), so an operand that starts
/// with `=` is an assignment of the empty name, not a command.
fn split_assignment(o: &OsString) -> Option<(OsString, OsString)> {
    let b = o.as_encoded_bytes();
    let eq = b.iter().position(|c| *c == b'=')?;
    Some((
        crate::platform::os_from_bytes(&b[..eq]),
        crate::platform::os_from_bytes(&b[eq + 1..]),
    ))
}

/// A message the reference prints as bytes: an invalid `-S` escape can name a byte that is
/// not UTF-8.
fn bytes_to_message(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned() // lint: allow(lossy) GNU prints the bytes as they are
}

/// GNU's own failure status (`EXIT_CANCELED`), which every usage error of `env` carries:
/// measured `env --bogus`, `env -0 … cmd` and `env -C …` all exit 125.
const ENV_FAILURE: u8 = 125;

/// The line `env.c` adds between a `getopt` complaint and the `Try '… --help'` line when
/// the option character glibc choked on was white space — the shape of a `#!` line that got
/// its arguments as one string, which is what `-S` exists for.
///
/// Measured: `env -i '-v '` and `env -i $'-v\tx'` print it (the invalid option character is
/// the space and the tab), `env -i '-Z '` does not (glibc stops on `Z` first), and neither
/// does `env '--bogus x'` (an unrecognized *long* option is not `optopt`). The same line
/// follows a failed `exec` of a name with white space in it (`run::exec_failed`).
pub const SHEBANG_NOTE: &str = "use -[v]S to pass options in shebang lines";

/// Whether `message` is glibc's `invalid option -- 'X'` with a white-space `X`.
fn invalid_space_option(message: &str) -> bool {
    let Some(rest) = message.strip_prefix("invalid option -- '") else {
        return false;
    };
    rest.as_bytes()
        .first()
        .is_some_and(|b| matches!(b, b' ' | b'\t' | b'\n' | 0x0b | b'\x0c' | b'\r'))
}

/// The note between an option error and the `Try` line (04 §2, `AppletImpl::usage_note`).
///
/// The core's getopt model answers the errors of the arguments as typed, so the question
/// here is the one it just answered: was the offending option character white space? `scan`
/// replays the same table and answers the same way.
pub fn usage_note(args: &[OsString], ctx: &ParseCtx) -> Option<String> {
    let table = OptTable::new(&command());
    let lookup = |k: &OsStr| ctx.env.get(k).cloned();
    let s = scan(args, &table, &lookup);
    match s.stopped {
        // The note is a line of its own, and the core writes what it is given verbatim
        // between the message and the `Try` line, so it carries its `env: ` prefix (04 §2).
        Some(Stop::Usage(m)) if invalid_space_option(&m) => {
            Some(format!("{}: {SHEBANG_NOTE}\n", ctx.prog))
        }
        _ => None,
    }
}

/// A `Stop::Usage` reaches `parse()` only for an argument the core's own check never saw —
/// a word a `-S` split produced — and `usage_note` is not called for `parse()`'s errors
/// (04 §2), so the shebang line goes into the message itself.
fn usage_error(msg: String, prog: &str) -> UsageError {
    if invalid_space_option(&msg) {
        UsageError::new(format!("{msg}\n{prog}: {SHEBANG_NOTE}"))
    } else {
        UsageError::new(msg)
    }
}

pub fn parse(m: &ArgMatches, c: &ParseCtx) -> Result<EnvArgs, UsageError> {
    // The values come from the replay below, not from clap (see the note above).
    let _ = m;
    let table = OptTable::new(&command());
    // `${VAR}` in a `-S` string comes from the environment the stage was given: GNU
    // expands it from `getenv` inside its option loop, before any `NAME=VALUE` operand is
    // put into the environment (measured: `env -S 'A=x echo ${A}'` prints an empty line).
    let lookup = |k: &OsStr| c.env.get(k).cloned();
    let mut s = scan(&c.args, &table, &lookup);
    if let Some(stop) = s.stopped.take() {
        return Err(match stop {
            Stop::Usage(msg) => usage_error(msg, &c.prog),
            Stop::Fatal(msg) => UsageError::fatal(msg, ENV_FAILURE),
        });
    }
    // `--help`/`--version` printed and ended the loop inside `env.c`, so neither of the
    // two checks below is reached (measured: `env -C /tmp --help` prints the help).
    if let Some(d) = s.display {
        return Ok(EnvArgs {
            display: Some(d),
            ..empty_args()
        });
    }
    // `-u NAME` with a name `unsetenv` refuses. `env.c:824-832` runs `unset_envvars()` only
    // when the environment is *not* being ignored — so `-i`, or a first operand of `-`, skips
    // the unsets entirely — and `env.c:173-184` answers a failed `unsetenv` with
    // `cannot unset ‘NAME’: Invalid argument` and `EXIT_CANCELED`, naming the first bad name
    // in order. Measured: `env -u A=B true`, `env -u '' true`, `env --unset= true`,
    // `env -u A -u =x true` and `env -u = true` print that and exit 125 (no `Try` line);
    // `env -i -u A=B`, `env -i -u '' true` and `env -u A=B - true` exit 0. It comes before
    // the two checks below, before chdir, before the exec and instead of printing (measured:
    // `env -0 -u A=B true`, `env -u A=B -C /nonexistent-dir-env true`,
    // `env -u A=B A=1 true`, `env -u A=B`).
    if !s.ignore_env {
        for name in &s.unset {
            let b = name.as_encoded_bytes();
            if b.is_empty() || b.contains(&b'=') {
                return Err(UsageError::fatal(
                    format!(
                        "cannot unset {}: Invalid argument",
                        gvnix_applet_api::quote_name(name, gvnix_applet_api::QuoteStyle::Locale)
                    ),
                    ENV_FAILURE,
                ));
            }
        }
    }
    // Spec card §2, "consistency": the reference answers these after the option loop and
    // after the unsets (`env.c:849-859`), so an option error, `--help` or an invalid `-u`
    // name above them wins.
    if s.null && !s.command.is_empty() {
        return Err(UsageError::new("cannot specify --null (-0) with command"));
    }
    if s.chdir.is_some() && s.command.is_empty() {
        return Err(UsageError::new("must specify command with --chdir (-C)"));
    }
    // Nothing in `env.c` between its option loop and the exec failed, so the out-of-scope
    // flag of spec card §3 is the answer. It comes last of the four checks above because
    // `env.c` accepts those six options and carries on: everything it dies on later comes
    // earlier for us too (measured — `env -v -0 true` and `env --list-signal-handling -0
    // true` are the reference's `cannot specify --null (-0) with command`, `env -v -C /tmp`
    // is its `must specify command with --chdir (-C)`, and `env --block-signal -u A=B
    // true` its `cannot unset ‘A=B’: Invalid argument`). What follows the refusal in
    // `env.c` — the debug trace, the printing, `chdir`, the `exec` — is out of scope (card
    // §3), so there is nothing later for it to lose to.
    if let Some(message) = s.refused {
        return Err(UsageError::new(message));
    }
    Ok(EnvArgs {
        ignore_env: s.ignore_env,
        null: s.null,
        unset: s.unset,
        chdir: s.chdir,
        sets: s.sets,
        command: s.command,
        display: None,
    })
}

fn empty_args() -> EnvArgs {
    EnvArgs {
        ignore_env: false,
        null: false,
        unset: Vec::new(),
        chdir: None,
        sets: Vec::new(),
        command: Vec::new(),
        display: None,
    }
}

/// The arguments of `argv` as the core would hand them to `parse()`: its own getopt check
/// trims the vector at a `--help`, clap parses what is left, and `ctx.args` is what clap
/// was given (04 §2). A vector the core *rejects* still reaches `parse()` this way, because
/// the replay answers the same questions; the ones it does not are tested through
/// `gvnix_applet_api::testing::run`.
#[cfg(test)]
pub(crate) fn parse_of(argv: &[&str]) -> Result<EnvArgs, UsageError> {
    let args: Vec<OsString> = argv.iter().skip(1).map(OsString::from).collect();
    let ctx = ParseCtx {
        prog: "env".into(),
        args: args.clone(),
        ..Default::default()
    };
    let m = command().try_get_matches_from(
        std::iter::once(OsString::from("env"))
            .chain(args.iter().cloned())
            .collect::<Vec<_>>(),
    );
    parse(
        &m.unwrap_or_else(|_| command().get_matches_from(Vec::<String>::new())),
        &ctx,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(argv: &[&str]) -> EnvArgs {
        parse_of(argv).unwrap_or_else(|e| panic!("{argv:?}: {}", e.message))
    }

    fn err(argv: &[&str]) -> String {
        parse_of(argv).expect_err("expected a usage error").message
    }

    /// A refused invocation, with the status and the extra lines it carries.
    fn usage(argv: &[&str]) -> UsageError {
        parse_of(argv).expect_err("expected a usage error")
    }

    // G3 item 1: every flag of spec card §2, alone and combined.
    #[test]
    fn every_in_scope_flag_is_read() {
        let a = ok(&["env", "-i", "-0"]);
        assert!(a.ignore_env && a.null);
        assert!(a.unset.is_empty() && a.chdir.is_none() && a.command.is_empty());

        let a = ok(&["env", "--ignore-environment"]);
        assert!(a.ignore_env);
        let a = ok(&["env", "--null"]);
        assert!(a.null);
        let a = ok(&["env", "-u", "A", "-u", "B"]);
        assert_eq!(a.unset, ["A", "B"].map(OsString::from));
        let a = ok(&["env", "--unset=A"]);
        assert_eq!(a.unset, [OsString::from("A")]);
        let a = ok(&["env", "-uA", "-uC"]);
        assert_eq!(a.unset, ["A", "C"].map(OsString::from));
        let a = ok(&["env", "-C", "/tmp", "true"]);
        assert_eq!(a.chdir, Some(OsString::from("/tmp")));
        let a = ok(&["env", "--chdir=/tmp", "true"]);
        assert_eq!(a.chdir, Some(OsString::from("/tmp")));
        // a repeated `-C` is the last one, as glibc's `optarg` overwrite is
        assert_eq!(
            ok(&["env", "-C", "/a", "-C", "/b", "true"]).chdir,
            Some(OsString::from("/b"))
        );
    }

    #[test]
    fn long_options_are_abbreviated_as_glibc_allows() {
        assert!(ok(&["env", "--null"]).null);
        assert!(ok(&["env", "--nu"]).null);
        assert_eq!(ok(&["env", "--un=A"]).unset, [OsString::from("A")]);
        assert!(ok(&["env", "--ignore-environment"]).ignore_env);
    }

    /// The cluster forms glibc reads: `-i0`, and a value that runs to the end of the
    /// cluster.
    #[test]
    fn short_options_cluster() {
        let a = ok(&["env", "-i0"]);
        assert!(a.ignore_env && a.null);
        let a = ok(&["env", "-uA", "-i"]);
        assert!(a.ignore_env);
        assert_eq!(a.unset, [OsString::from("A")]);
    }

    /// Spec card §2: `NAME=VALUE…`, in the order given, split at the first `=`.
    #[test]
    fn assignments_keep_their_order_and_split_at_the_first_equals() {
        let a = ok(&["env", "A=1", "B=2=x", "C="]);
        assert_eq!(
            a.sets,
            vec![
                (OsString::from("A"), OsString::from("1")),
                (OsString::from("B"), OsString::from("2=x")),
                (OsString::from("C"), OsString::from("")),
            ]
        );
        // GNU's `putenv` accepts an empty name: `env -i =a` prints `=a` (measured).
        let a = ok(&["env", "-i", "=a"]);
        assert_eq!(a.sets, vec![(OsString::from(""), OsString::from("a"))]);
        assert!(a.command.is_empty());
    }

    /// Spec card §7.5: a name `unsetenv` refuses is `cannot unset ‘NAME’: Invalid argument`
    /// with 125 (`env.c:173-184`), and `-i` never attempts the unsets (`env.c:824-832`).
    #[test]
    fn an_invalid_unset_name_is_fatal_and_ignore_environment_skips_them() {
        for (argv, name) in [
            (&["env", "-u", "A=B", "true"][..], "A=B"),
            (&["env", "-u", "", "true"][..], ""),
            (&["env", "--unset=", "true"][..], ""),
            (&["env", "-u", "="][..], "="),
            (&["env", "-0", "-u", "A=B", "true"][..], "A=B"),
            (&["env", "-u", "A=B", "-C", "/tmp", "true"][..], "A=B"),
            (&["env", "-u", "A=B", "-u", "", "true"][..], "A=B"),
            (&["env", "-u", "A=B"][..], "A=B"),
        ] {
            let e = usage(argv);
            assert_eq!(
                (e.message.as_str(), e.code),
                (
                    format!("cannot unset ‘{name}’: Invalid argument").as_str(),
                    Some(125)
                ),
                "{argv:?}"
            );
            // `error(EXIT_CANCELED, errno, …)` prints the line and exits: no `Try` line.
            assert!(!e.hint, "{argv:?}");
        }
        // `-i`, or a first operand of `-`, skips `unset_envvars` entirely (measured: exit 0)
        for argv in [
            &["env", "-i", "-u", "A=B"][..],
            &["env", "-i", "-u", "", "true"][..],
            &["env", "-i", "--unset="][..],
            &["env", "-u", "A=B", "-", "true"][..],
        ] {
            let a = ok(argv);
            assert!(a.ignore_env, "{argv:?}");
        }
        // a name that is merely absent is not an invalid one
        let a = ok(&["env", "-u", "NOPE", "true"]);
        assert_eq!(a.command, ["true"].map(OsString::from));
    }

    /// The command is the first operand with no `=`, and every operand after it is its
    /// argument — even one that looks like an option or an assignment (spec card §2, §7).
    #[test]
    fn the_command_ends_the_assignment_region() {
        let a = ok(&["env", "A=1", "printenv", "A", "-i", "B=2"]);
        assert_eq!(
            a.command,
            ["printenv", "A", "-i", "B=2"].map(OsString::from)
        );
        assert_eq!(a.sets.len(), 1);
        // GNU's `+` optstring: an option after an operand is the command (measured).
        let a = ok(&["env", "A=1", "-i", "printenv", "A"]);
        assert_eq!(a.command, ["-i", "printenv", "A"].map(OsString::from));
        assert!(!a.ignore_env);
        // an empty operand is a command of its own: `env -i ''` is exit 127 (measured)
        let a = ok(&["env", "-i", ""]);
        assert_eq!(a.command, [OsString::from("")]);
    }

    /// "A mere - implies -i", and only as the first operand (measured: `env -` prints an
    /// empty environment, `env - -` and `env A=1 -` answer 127 about `-`).
    #[test]
    fn a_leading_single_dash_implies_ignore_environment() {
        let a = ok(&["env", "-"]);
        assert!(a.ignore_env && a.command.is_empty());
        let a = ok(&["env", "-", "A=1", "printenv", "A"]);
        assert!(a.ignore_env);
        assert_eq!(a.command, ["printenv", "A"].map(OsString::from));
        let a = ok(&["env", "-", "-"]);
        assert!(a.ignore_env);
        assert_eq!(a.command, [OsString::from("-")]);
        let a = ok(&["env", "A=1", "-"]);
        assert!(!a.ignore_env);
        assert_eq!(a.command, [OsString::from("-")]);
        // `--` does not change where the `-` of the usage line sits (`env -- -` is -i)
        let a = ok(&["env", "--", "-"]);
        assert!(a.ignore_env && a.command.is_empty());
    }

    #[test]
    fn end_of_options_keeps_hyphen_leading_operands_as_data() {
        let a = ok(&["env", "--", "-i", "true"]);
        assert!(!a.ignore_env);
        assert_eq!(a.command, ["-i", "true"].map(OsString::from));
    }

    /// Spec card §2: `-S` splits, and the words it produces are re-read as arguments.
    #[test]
    fn split_string_splices_its_words_into_the_argument_list() {
        let a = ok(&["env", "-S", "echo a b"]);
        assert_eq!(a.command, ["echo", "a", "b"].map(OsString::from));
        // a word that is an option is taken as one (`-i` here, measured with GNU)
        let a = ok(&["env", "-S", "-i true"]);
        assert!(a.ignore_env);
        assert_eq!(a.command, [OsString::from("true")]);
        // a word that is an assignment is taken as one
        let a = ok(&["env", "-S", "A=1 printenv A"]);
        assert_eq!(a.sets, vec![(OsString::from("A"), OsString::from("1"))]);
        assert_eq!(a.command, ["printenv", "A"].map(OsString::from));
        // measured: GNU prints `a -S b` for `-S 'echo a' -S 'b'`, because the second `-S`
        // is an argument of `echo` by then, not an option
        let a = ok(&["env", "-S", "echo a", "-S", "b"]);
        assert_eq!(a.command, ["echo", "a", "-S", "b"].map(OsString::from));
        // inline and cluster forms take the same slot
        let a = ok(&["env", "-Secho inline"]);
        assert_eq!(a.command, ["echo", "inline"].map(OsString::from));
        let a = ok(&["env", "--split-string=echo x"]);
        assert_eq!(a.command, ["echo", "x"].map(OsString::from));
        let a = ok(&["env", "-iSecho x"]);
        assert!(a.ignore_env);
        assert_eq!(a.command, ["echo", "x"].map(OsString::from));
        // `-S ''` produces no word at all (`env -S ''` prints the environment)
        let a = ok(&["env", "-S", ""]);
        assert!(a.command.is_empty() && !a.ignore_env);
    }

    /// `${VAR}` in a `-S` string is looked up in the stage's environment — the one GNU
    /// reads with `getenv` inside its option loop, before any assignment.
    #[test]
    fn split_string_expands_variables_from_the_stage_environment() {
        // `ctx.args` is what the core hands `parse()`: no `argv[0]` (04 §2).
        let args: Vec<OsString> = ["-S", "echo ${GREET}!"]
            .iter()
            .map(OsString::from)
            .collect();
        let mut env = std::collections::BTreeMap::new();
        env.insert(OsString::from("GREET"), OsString::from("hello there"));
        let ctx = ParseCtx {
            prog: "env".into(),
            args: args.clone(),
            env: env.clone(),
            ..Default::default()
        };
        let m = command()
            .try_get_matches_from(
                std::iter::once(OsString::from("env")).chain(args.iter().cloned()),
            )
            .expect("clap accepts the core's arguments");
        let a = parse(&m, &ctx).expect("parse");
        // the value is put into the word being built, not split again: `echo` gets the one
        // argument `hello there!` (measured: `env -S 'echo [${PATH}]'` prints it whole)
        assert_eq!(a.command, ["echo", "hello there!"].map(OsString::from));
        // an unset variable expands to nothing and starts no argument
        env.remove(OsString::from("GREET").as_os_str());
        let ctx = ParseCtx { env, ..ctx.clone() };
        let a = parse(&m, &ctx).expect("parse");
        assert_eq!(a.command, ["echo", "!"].map(OsString::from));
    }

    /// Spec card §3: out of scope, listed in `--help`, refused here.
    #[test]
    fn out_of_scope_flags_are_refused_in_the_order_they_come() {
        for (argv, name) in [
            (vec!["env", "-v"], "-v"),
            (vec!["env", "--debug"], "--debug"),
            (vec!["env", "--block-signal"], "--block-signal"),
            (vec!["env", "--block-signal=PIPE"], "--block-signal"),
            (vec!["env", "--default-signal=13"], "--default-signal"),
            (vec!["env", "--ignore-signal="], "--ignore-signal"),
            (
                vec!["env", "--list-signal-handling"],
                "--list-signal-handling",
            ),
            (vec!["env", "-i", "--debug"], "--debug"),
            // a `-S` word is a flag like any other
            (vec!["env", "-S", "-v true"], "-v"),
        ] {
            let e = parse_of(&argv).expect_err("refused");
            assert_eq!(
                e.message,
                format!("option '{name}' is not supported by gvnix yet"),
                "{argv:?}"
            );
            assert!(e.hint, "{argv:?}");
        }
    }

    /// The same refusal, in its place in the answer order. `env.c` accepts all six of those
    /// options, so its loop carries on and can still die on what follows: `--help`, a glibc
    /// error, `unset_envvars`, and the two consistency checks of `env.c:849-859` all come
    /// first. Measured against the reference; the four usage errors are `tests/gnu-diff.yaml`
    /// rows, the `--help` shapes are `env-err-refused-then-help`.
    #[test]
    fn an_out_of_scope_refusal_loses_to_everything_env_c_dies_on_first() {
        for flag in ["-v", "--debug", "--block-signal", "--ignore-signal=13"] {
            assert_eq!(
                ok(&["env", flag, "--help"]).display,
                Some(Display::Help),
                "{flag} before --help"
            );
            assert_eq!(
                ok(&["env", flag, "--version"]).display,
                Some(Display::Version),
                "{flag} before --version"
            );
        }
        for flag in ["-v", "--list-signal-handling"] {
            assert_eq!(
                err(&["env", flag, "-0", "true"]),
                "cannot specify --null (-0) with command",
                "{flag}"
            );
        }
        assert_eq!(
            err(&["env", "-v", "-C", "/tmp"]),
            "must specify command with --chdir (-C)"
        );
        for flag in ["-v", "--block-signal"] {
            assert_eq!(
                err(&["env", flag, "-u", "A=B", "true"]),
                "cannot unset ‘A=B’: Invalid argument",
                "{flag}"
            );
        }
        // a glibc error of a `-S` word is the loop's last error, note and all
        assert_eq!(
            err(&["env", "--block-signal", "-S", "'-i '"]),
            "invalid option -- ' '\nenv: use -[v]S to pass options in shebang lines"
        );
        // and with nothing else to answer, the refusal is the answer, first flag named
        assert_eq!(
            err(&["env", "--block-signal", "-i", "true", "--debug"]),
            "option '--block-signal' is not supported by gvnix yet"
        );
    }

    /// glibc's wording, which the core produces from the same table (04 §2).
    #[test]
    fn usage_errors_are_glibc() {
        assert_eq!(err(&["env", "--bogus"]), "unrecognized option '--bogus'");
        assert_eq!(err(&["env", "-Z"]), "invalid option -- 'Z'");
        assert_eq!(err(&["env", "-a", "x"]), "invalid option -- 'a'");
        assert_eq!(err(&["env", "-h"]), "invalid option -- 'h'");
        assert_eq!(err(&["env", "-V"]), "invalid option -- 'V'");
        assert_eq!(
            err(&["env", "--i"]),
            "option '--i' is ambiguous; possibilities: '--ignore-environment' '--ignore-signal'"
        );
        assert_eq!(
            err(&["env", "--n=x"]),
            "option '--null' doesn't allow an argument"
        );
        assert_eq!(err(&["env", "-u"]), "option requires an argument -- 'u'");
        assert_eq!(
            err(&["env", "--unset"]),
            "option '--unset' requires an argument"
        );
    }

    /// GNU's own two usage errors, both `EXIT_CANCELED` (measured).
    #[test]
    fn null_needs_no_command_and_chdir_needs_one() {
        assert_eq!(
            err(&["env", "-0", "-i", "/bin/true"]),
            "cannot specify --null (-0) with command"
        );
        assert_eq!(
            err(&["env", "-C", "/tmp"]),
            "must specify command with --chdir (-C)"
        );
        // `-0` is answered first: `env.c` dies where it finds the command.
        assert_eq!(
            err(&["env", "-0", "-C", "/nonexistent", "true"]),
            "cannot specify --null (-0) with command"
        );
        // …and both lose to `--help`, which glibc prints inside the option loop.
        assert_eq!(
            ok(&["env", "-C", "/tmp", "--help"]).display,
            Some(Display::Help)
        );
    }

    /// A `-S` refusal is `die()`, not `usage()`: no `Try 'env --help'` line (measured).
    #[test]
    fn split_string_errors_are_not_usage_errors() {
        for (s, msg) in [
            ("echo \"a", "no terminating quote in -S string"),
            ("echo a\\", "invalid backslash at end of string in -S"),
            (
                "echo \"\\c\"",
                "'\\c' must not appear in double-quoted -S string",
            ),
            ("echo \\q", "invalid sequence '\\q' in -S"),
            (
                "echo $x",
                "only ${VARNAME} expansion is supported, error at: $x",
            ),
            (
                "echo ${A-B}",
                "only ${VARNAME} expansion is supported, error at: ${A-B}",
            ),
        ] {
            let argv = ["env", "-S", s];
            let e = parse_of(&argv).expect_err("refused");
            assert_eq!(e.message, msg, "{s:?}");
            assert!(!e.hint, "{s:?} has no Try line");
            assert_eq!(e.code, Some(125), "{s:?}");
        }
    }

    /// G11: every option of GNU's `env --help` is listed, in scope or not — an
    /// out-of-scope flag stays visible and is refused by `parse` (08 §2).
    #[test]
    fn help_lists_gnus_whole_option_table() {
        let h = help_text();
        for line in [
            "-i, --ignore-environment",
            "-0, --null",
            "-u, --unset <NAME>",
            "-C, --chdir <DIR>",
            "-S, --split-string <S>",
            "--block-signal[=<SIG>]",
            "--default-signal[=<SIG>]",
            "--ignore-signal[=<SIG>]",
            "--list-signal-handling",
            "-v, --debug",
            "--help",
            "--version",
        ] {
            assert!(h.contains(line), "--help misses `{line}`:\n{h}");
        }
        // the usage line and the two notes GNU's own help carries
        assert!(
            h.contains("env [OPTION]... [-] [NAME=VALUE]... [COMMAND [ARG]...]"),
            "{h}"
        );
        assert!(h.contains("A mere - implies -i."), "{h}");
        assert!(h.contains("127  if COMMAND cannot be found"), "{h}");
        // and none of the reserved gvnix options (04 §8)
        for r in ["--sql", "--select", "--emit", "--port"] {
            assert!(!h.contains(&format!(" {r},")), "`{r}` is the core's");
        }
    }

    #[test]
    fn version_names_gvnix_and_the_reference() {
        let v = version_text();
        assert!(
            v.starts_with(&String::from("env (gvnix, GNU coreutils compatible) 9.4")),
            "{v}"
        );
        assert!(v.contains("GNU coreutils 9.4"), "{v}");
    }

    /// GNU's shebang note: the option character glibc choked on was white space (measured
    /// `env -i '-v '`, `env -i $'-v\tx'`; *not* for `-Z ` or `'--bogus x'`).
    #[test]
    fn the_shebang_note_follows_an_invalid_space_option() {
        assert!(invalid_space_option("invalid option -- ' '"));
        assert!(invalid_space_option("invalid option -- '\t'"));
        assert!(!invalid_space_option("invalid option -- 'Z'"));
        assert!(!invalid_space_option("unrecognized option '--bogus x'"));
        assert!(!invalid_space_option("option requires an argument -- 'u'"));

        let ctx = ParseCtx {
            prog: "env".into(),
            ..Default::default()
        };
        let os = |v: &[&str]| -> Vec<OsString> { v.iter().map(OsString::from).collect() };
        let note = Some("env: use -[v]S to pass options in shebang lines\n".to_string());
        for argv in [
            os(&["-i "]),
            os(&["-i", "-0 x"]),
            os(&["-0\tx"]),
            os(&["-0\tz", "-i"]),
        ] {
            assert_eq!(usage_note(argv.as_slice(), &ctx), note, "{argv:?}");
        }
        for argv in [
            os(&["-Z "]),
            os(&["--bogus x"]),
            os(&["-u"]),
            os(&["-i"]),
            os(&["-v"]),
        ] {
            assert_eq!(usage_note(argv.as_slice(), &ctx), None, "{argv:?}");
        }
        // `-v ` answers the space, not the out-of-scope refusal: the reference accepts `-v`
        // and its loop carries on to the space, so the refusal is deferred (`Scan::refused`)
        // and the note belongs to the error that comes first (measured).
        assert_eq!(usage_note(&os(&["-v "]), &ctx), note);
        assert_eq!(usage_note(&os(&["-v", "-0\tz"]), &ctx), note);
    }

    /// The same note, added by `parse` for a word a `-S` split produced — the core's check
    /// never sees those, and `usage_note` is not called for `parse()`'s errors (04 §2).
    #[test]
    fn a_split_word_gets_the_note_in_its_message() {
        let e = parse_of(&["env", "-S", "'-i '"]).expect_err("refused");
        assert_eq!(
            e.message,
            "invalid option -- ' '\nenv: use -[v]S to pass options in shebang lines"
        );
        assert!(e.hint, "the Try line still follows");
    }

    #[test]
    fn help_and_version_end_the_loop() {
        assert_eq!(ok(&["env", "--help"]).display, Some(Display::Help));
        assert_eq!(ok(&["env", "--version"]).display, Some(Display::Version));
        // glibc prints from inside the loop: what follows is never looked at
        assert_eq!(
            ok(&["env", "--help", "--bogus"]).display,
            Some(Display::Help)
        );
        // …and what came before still wins
        assert!(err(&["env", "--bogus", "--help"]).starts_with("unrecognized option"));
    }
}
