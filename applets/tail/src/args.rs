use crate::upstream::{self, Mode};
use gvnix_applet_api::getopt::{LongMatch, OptTable, ValueKind};
use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2). `command()` starts from upstream `uu_app()` (08 §1.1),
// with the long options in GNU's `long_options` order (tail.c:232-248) so an ambiguous
// abbreviation lists the candidates in the reference's order:
//   -c, --bytes=[+]NUM, -f, --follow[=name|descriptor], -n, --lines=[+]NUM,
//   --max-unchanged-stats=N, ---disable-inotify (undocumented), --pid=PID,
//   ---presume-input-pipe (undocumented), -q, --quiet, --silent, --retry,
//   -s, --sleep-interval=N, -v, --verbose, -z, --zero-terminated, --help, --version,
//   FILE… / — operands; `-` is stdin and may repeat.
// GNU's optstring is `"c:n:fFqs:vz0123456789"`: the digits are options, which is how
// `tail f -1` reaches `option used in invalid context -- 1`, and the obsolete `-NUM…` /
// `+NUM…` form is read by `tail.c` itself, before getopt, for the first argument only.
//
// No value is checked by clap: the options are replayed over `ctx.args` by `scan` below,
// because GNU's messages and exit status are not clap's (`tail -c x` prints one message,
// exit 1, and no `Try 'tail --help'` line, while `tail -x` prints both).

/// The ids are upstream's (`src/uu/tail/src/args.rs`), except `HELP`/`VERSION`, which the
/// core recognises as glibc's option-loop exit points (04 §2).
mod options {
    pub const BYTES: &str = "bytes";
    pub const FOLLOW: &str = "follow";
    /// The short `-f`, which takes no argument at all in glibc's optstring; the long
    /// `--follow` is the one with the optional value.
    pub const FOLLOW_SHORT: &str = "follow-short";
    pub const LINES: &str = "lines";
    pub const MAX_UNCHANGED_STATS: &str = "max-unchanged-stats";
    pub const DISABLE_INOTIFY: &str = "disable-inotify";
    /// GNU's spelling of the other hidden hook, with its leading dash.
    pub const INOTIFY_GNU: &str = "-disable-inotify";
    pub const PID: &str = "pid";
    pub const PRESUME_INPUT_PIPE: &str = "presume-input-pipe";
    /// GNU's own spelling of the hidden test hook, with a leading dash: the token is
    /// `---presume-input-pipe`. clap will not take a long name starting with `-`, so
    /// the option's clap long is a stand-in GNU has no option for (`scan` refuses it);
    /// the getopt table keeps GNU's dashed name, so `--p` stays a unique prefix of
    /// `--pid` (job 333, measured against GNU tail 9.4).
    pub const PRESUME_GNU: &str = "-presume-input-pipe";
    pub const PRESUME_STANDIN: &str = "xpresume-input-pipe";
    pub const QUIET: &str = "quiet";
    /// `-q`'s other long name (`tail.c`'s `long_options` has both).
    pub const SILENT: &str = "silent";
    pub const RETRY: &str = "retry";
    pub const SLEEP_INT: &str = "sleep-interval";
    pub const VERBOSE: &str = "verbose";
    pub const ZERO: &str = "zero-terminated";
    pub const FOLLOW_RETRY: &str = "F";
    pub const FILE: &str = "file";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

/// `--help`/`--version`: glibc prints from inside the option loop and exits, so it wins
/// over anything after it and loses only to an error before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// `follow_mode` + `forever` in `tail.c` (87-98, 173): whether to follow, and whether to
/// follow the *name* (reopen it when it is rotated away) or the *descriptor* that the
/// initial open produced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Follow {
    /// Not following.
    Off,
    /// `--follow=name`, and `-F` (which also sets `--retry`).
    Name,
    /// `-f`, `--follow`, `--follow=descriptor`: the opened descriptor.
    Descriptor,
}

impl Follow {
    /// GNU's `forever`.
    pub fn on(self) -> bool {
        !matches!(self, Follow::Off)
    }
}

#[derive(Clone, Debug)]
pub struct TailArgs {
    pub mode: Mode,
    pub quiet: bool,
    pub verbose: bool,
    pub zero: bool,
    /// Which of GNU's two follow modes, if any (`tail.c`'s `forever` + `follow_mode`,
    /// 87-98, 173): `-f`/`--follow[=…]` choose `descriptor`, `-F` chooses `name` and
    /// implies `--retry`.
    pub follow: Follow,
    /// `--retry` was given: without following GNU ignores it with a warning; with
    /// `--follow=descriptor` it warns that it only covers the initial open.
    pub retry: bool,
    /// `--pid=PID` as parsed; `0` is GNU's "no pid" and warns not.
    pub pid: u32,
    /// `-s N` as parsed. A follow-mode setting; the option loop validates the value
    /// whatever the rest of the arguments say, so the value is kept.
    pub sleep_interval: Option<f64>,
    /// GNU's hidden test hooks. gvnix has one read strategy per input shape (the contract
    /// gives no seek on an operand), so they are accepted and have no effect, except
    /// `---disable-inotify`, which asks for the polling wait (spec card §6).
    pub presume_input_pipe: bool,
    pub disable_inotify: bool,
    pub operands: Vec<OsString>,
    pub display: Option<Display>,
    /// A diagnostic GNU prints inside the option loop (a rejected count, a digit out of
    /// context, a bad `-s`/`--pid`/obsolete number): one message, exit 1, no
    /// `Try 'tail --help'` line — so it is not a `UsageError`; `run` prints it as an
    /// error record. `None` is the normal case.
    pub error: Option<String>,
    /// `tail.c:2357-2358` — `cannot follow '-' by name`: `main`'s check, after the
    /// option loop, on the operands ("when following by name, there must be a name").
    /// `run` reports it before anything is opened; `parse` records the decision here
    /// and only there — never on a cut (`options_cut`, api-0.80), where GNU's answer
    /// is the core's getopt error instead (NOTES.md, "In-loop and post-loop checks").
    pub name_required: bool,
}

fn flag(id: &'static str, short: char, long: &'static str, help: &'static str) -> Arg {
    Arg::new(id)
        .short(short)
        .long(long)
        .action(ArgAction::SetTrue)
        .help(help)
}

fn count(id: &'static str, short: char, long: &'static str, help: &'static str) -> Arg {
    Arg::new(id)
        .short(short)
        .long(long)
        .value_name("[+]NUM")
        .action(ArgAction::Set)
        // A value is required, as in GNU's optstring `c:n:`: that is what makes the core's
        // getopt model answer `option requires an argument -- 'c'` and take `-c "- 3"` as
        // one argument. A *missing* value never reaches clap: the model rejects it first.
        .num_args(1)
        .allow_hyphen_values(true)
        .value_parser(value_parser!(OsString))
        .help(help)
}

/// A value-taking option with no short name.
fn value(
    id: &'static str,
    long: &'static str,
    value_name: &'static str,
    help: &'static str,
) -> Arg {
    Arg::new(id)
        .long(long)
        .value_name(value_name)
        .action(ArgAction::Set)
        .num_args(1)
        .allow_hyphen_values(true)
        .value_parser(value_parser!(OsString))
        .help(help)
}

// upstream: src/uu/tail/src/args.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uu_app`),
// adapted: GNU's `long_options` order and optstring (including the undocumented
// `---presume-input-pipe`/`---disable-inotify` and the digit options), English help text,
// no uucore localization, `--help`/`--version` long-only because GNU rejects `-h`/`-V`,
// `--follow`/`-F`/`--max-unchanged-stats` declared so `--help` lists them but answered by
// `parse` (spec card §2 M5, §3), and no `default_value("-")` for the operands (the core's
// `open_operands` reads stdin when there are none, and `tail -1 -` must know that `-` is
// the stage input).
pub fn command() -> clap::Command {
    use options::*;
    let mut cmd = clap::Command::new("tail")
        .about("Output the last part of files.")
        .override_usage("tail [OPTION]... [FILE]...")
        // GNU's layout: usage, summary, options. clap's default puts the summary first.
        .help_template("{usage-heading} {usage}\n\n{about-with-newline}\n{options}\n{after-help}")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .args_override_self(true)
        .infer_long_args(true)
        .arg(count(
            BYTES,
            'c',
            BYTES,
            "output the last NUM bytes; or use -c +NUM to output starting with byte \
                 NUM of each file",
        ))
        // glibc's optstring (`tail.c:94`, `"c:n:fFqs:vz0123456789"`) gives `-f` **no**
        // argument; only `long_options`' `--follow` has an optional one, and clap cannot
        // split that across one declaration. Two args, as the reference sees them; `-f`
        // means `--follow=descriptor` (tail.c:85 `DEFAULT_FOLLOW_MODE`).
        .arg(
            Arg::new(FOLLOW_SHORT)
                .short('f')
                .action(ArgAction::SetTrue)
                .help(
                    "output appended data as the file grows;\n\
                         an absent option argument means 'descriptor'",
                ),
        )
        .arg(
            Arg::new(FOLLOW)
                .long(FOLLOW)
                .value_name("name|descriptor")
                .action(ArgAction::Set)
                .num_args(0..=1)
                .require_equals(true)
                .help(
                    "output appended data as the file grows;\n\
                         an absent option argument means 'descriptor'",
                ),
        )
        .arg(count(
            LINES,
            'n',
            LINES,
            "output the last NUM lines, instead of the last 10;\n\
                         or use -n +NUM to output starting with line NUM",
        ))
        .arg(value(
            MAX_UNCHANGED_STATS,
            MAX_UNCHANGED_STATS,
            "N",
            "with --follow=name, reopen a FILE which has not\n\
                         changed size after N (default 5) iterations\n\
                         to see if it has been unlinked or renamed\n\
                         (this is the usual case of rotated log files);\n\
                         with inotify, this option is rarely useful",
        ))
        .arg(
            Arg::new(DISABLE_INOTIFY)
                .long(DISABLE_INOTIFY)
                .alias("-disable-inotify")
                .action(ArgAction::SetTrue)
                .hide(true),
        )
        .arg(value(
            PID,
            PID,
            "PID",
            "with -f, terminate after process ID, PID dies",
        ))
        .arg(
            Arg::new(PRESUME_INPUT_PIPE)
                .long(PRESUME_STANDIN)
                .alias(PRESUME_GNU)
                .action(ArgAction::SetTrue)
                .hide(true),
        )
        .arg(
            flag(QUIET, 'q', QUIET, "never output headers giving file names").visible_alias(SILENT),
        )
        .arg(
            Arg::new(RETRY)
                .long(RETRY)
                .action(ArgAction::SetTrue)
                .help("keep trying to open a file if it is inaccessible"),
        )
        .arg(
            value(
                SLEEP_INT,
                SLEEP_INT,
                "N",
                "with -f, sleep for approximately N seconds \
                         (default 1.0) between iterations",
            )
            .short('s'),
        )
        .arg(flag(
            VERBOSE,
            'v',
            VERBOSE,
            "always output headers giving file names",
        ))
        .arg(flag(ZERO, 'z', ZERO, "line delimiter is NUL, not newline"))
        .arg(
            Arg::new(FOLLOW_RETRY)
                .short('F')
                .action(ArgAction::SetTrue)
                .help("same as --follow=name --retry"),
        )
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
            Arg::new(FILE)
                .action(ArgAction::Append)
                .num_args(0..)
                .value_parser(value_parser!(OsString)),
        )
        .after_help(
            "With no FILE, or when FILE is -, read standard input.\n\n\
             NUM may have a multiplier suffix:\nb 512, kB 1000, K 1024, MB 1000*1000, \
             M 1024*1024, GB 1000*1000*1000, G 1024*1024*1024, and so on for T, P, E, \
             Z, Y, R, Q. Binary prefixes can be used, too: KiB=K, MiB=M, and so on.\n\n\
             -NUM (obsolete) means the same as -n NUM, as in `tail -2 file`; a trailing \
             b, c or l has its old meaning (b multiplies the count by 512) and a following \
             f is --follow. +NUM means the same as -n +NUM.",
        );
    // The obsolete form's letters that are not options (`tail -b f` is 5120 bytes, `tail
    // -l f` is ten lines, spec card §2 "obsolete forms") must not be rejected by clap or
    // by the core's option model before `parse` has tried the obsolete reading; `scan`
    // answers GNU's `invalid option -- 'b'` for them anywhere else.
    for (id, c) in [("letter-b", 'b'), ("letter-l", 'l')] {
        cmd = cmd.arg(Arg::new(id).short(c).action(ArgAction::SetTrue).hide(true));
    }
    // GNU's optstring lists the digits, so `tail f -1` is an option error, not an operand.
    for (n, d) in (b'0'..=b'9').enumerate() {
        cmd = cmd.arg(
            Arg::new(OBSOLETE[n])
                .short(d as char)
                .action(ArgAction::Set)
                .num_args(0..=1)
                .value_parser(value_parser!(OsString))
                .hide(true),
        );
    }
    cmd
}

/// Ids for GNU's digit options (their names never appear in a message).
const OBSOLETE: [&str; 10] = [
    "digit-0", "digit-1", "digit-2", "digit-3", "digit-4", "digit-5", "digit-6", "digit-7",
    "digit-8", "digit-9",
];

/// The text of `tail --help` (stdout, exit 0) and of `tail --version`. G11 asks for every
/// in-scope option to be listed; the wording follows GNU's usage and option rows.
pub fn help_text() -> String {
    let mut t = command().render_help().to_string();
    if !t.ends_with('\n') {
        t.push('\n');
    }
    t
}

pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Tail as gvnix_applet_api::AppletImpl>::META)
}

/// How the option loop stopped.
#[derive(Debug)]
enum Stop {
    /// A glibc option error: printed with the `Try 'tail --help'` line.
    Usage(String),
    /// A diagnostic GNU prints from inside the option loop: one message, exit 1, no
    /// `Try` line.
    Refused(String),
}

/// The result of the replay: everything `tail.c` keeps in its option loop.
#[derive(Debug)]
struct Scan {
    mode: Mode,
    /// `tail.c`'s `from_start`: set by any count with a `+` (or by the obsolete form's
    /// `+…`), and **never reset** — a later `-n 3` still counts from the start
    /// (tail.c:2128-2130, 2155-2167). Only the unit (`count_lines`) and the number
    /// (`n_units`) are replaced by a later option.
    from_start: bool,
    quiet: bool,
    verbose: bool,
    zero: bool,
    follow: Follow,
    retry: bool,
    pid: u32,
    sleep: Option<f64>,
    presume: bool,
    inotify_off: bool,
    display: Option<Display>,
    operands: Vec<OsString>,
    stopped: Option<Stop>,
}

// upstream: `tail.c`'s `parse_options` option loop (coreutils 9.4, lines 2140-2251),
// adapted to the core's getopt model (04 §2): the arguments are walked in glibc's order
// and each answer is GNU's exact text. clap's matches are not used: they cannot produce
// the wording or the exit status (see the note above). The core runs the same model over
// the arguments before `parse` is called; this replay is what turns the options into
// values, and it also covers the obsolete expansion below, which the core never sees.
//
// `cut` says the arguments are a cut (`ParseCtx::options_cut`, api-0.80): the only
// difference is `--max-unchanged-stats`, whose *option* the spec card leaves out of
// scope (§3, refused by `unsupported` below) while `tail.c`'s loop checks only its
// *value* (`case MAX_UNCHANGED_STATS_OPTION`, 2183-2188) — on a cut only the value
// is checked, so a bad N gets GNU's message and a good one lets the loop continue.
fn scan(args: &[OsString], table: &OptTable, cut: bool) -> Scan {
    let mut s = Scan {
        mode: Mode::default(),
        from_start: false,
        quiet: false,
        verbose: false,
        zero: false,
        follow: Follow::Off,
        retry: false,
        pid: 0,
        sleep: None,
        presume: false,
        inotify_off: false,
        display: None,
        operands: Vec::new(),
        stopped: None,
    };
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        i += 1;
        let b = a.as_encoded_bytes();
        // glibc's own wording quotes the argument as typed; option text is ASCII, and a
        // non-UTF-8 argument is rejected below before that matters (NOTES.md).
        let tok = String::from_utf8_lossy(b).into_owned(); // lint: allow(lossy) glibc messages
        if b == b"--" {
            s.operands.extend_from_slice(&args[i..]);
            return s;
        }
        if let Some(long) = b.strip_prefix(b"--") {
            let (name, inline): (&[u8], Option<&[u8]>) = match long.iter().position(|c| *c == b'=')
            {
                Some(p) => (&long[..p], Some(&long[p + 1..])),
                None => (long, None),
            };
            let key = String::from_utf8_lossy(name); // lint: allow(lossy) names are ASCII
            let (full, kind) = match table.lookup_long(&key) {
                LongMatch::Found(full, kind) => (full, kind),
                LongMatch::Ambiguous(c) => {
                    let list: Vec<String> = c.iter().map(|n| format!("'--{n}'")).collect();
                    s.stopped = Some(Stop::Usage(format!(
                        "option '{tok}' is ambiguous; possibilities: {}",
                        list.join(" ")
                    )));
                    return s;
                }
                LongMatch::None => {
                    s.stopped = Some(Stop::Usage(format!("unrecognized option '{tok}'")));
                    return s;
                }
            };
            // upstream (and clap) can only spell the two hidden options without their
            // leading dash; GNU's long options are `-disable-inotify` and
            // `-presume-input-pipe`, so `--disable-inotify`/`--presume-input-pipe` are
            // not options at all (measured: `unrecognized option`). The stand-in clap
            // long of `---presume-input-pipe` is GNU's no-such-option too.
            if full == options::PRESUME_STANDIN
                || ((full == options::DISABLE_INOTIFY || full == options::PRESUME_INPUT_PIPE)
                    && !b.starts_with(b"---"))
            {
                s.stopped = Some(Stop::Usage(format!("unrecognized option '--{key}'")));
                return s;
            }
            match (kind, inline) {
                (ValueKind::None, Some(_)) => {
                    s.stopped = Some(Stop::Usage(format!(
                        "option '--{full}' doesn't allow an argument"
                    )));
                    return s;
                }
                (ValueKind::None, None) => {
                    if !apply_long_flag(&mut s, &full) {
                        return s; // `--help`/`--version`, or an unsupported option
                    }
                }
                (ValueKind::Required | ValueKind::Optional, Some(v)) => {
                    if !apply_long_value(&mut s, &full, v, cut) {
                        return s;
                    }
                }
                (ValueKind::Required, None) => {
                    if i >= args.len() {
                        s.stopped = Some(Stop::Usage(format!(
                            "option '--{full}' requires an argument"
                        )));
                        return s;
                    }
                    let v = args[i].as_encoded_bytes();
                    i += 1;
                    if !apply_long_value(&mut s, &full, v, cut) {
                        return s;
                    }
                }
                // `--follow` with no `=`: glibc's `optional_argument` takes no value
                // unless it is attached, and means the option's default ("descriptor").
                (ValueKind::Optional, None) => {
                    if !apply_long_flag(&mut s, &full) {
                        return s;
                    }
                }
            }
            continue;
        }
        let Some(cluster) = b.strip_prefix(b"-").filter(|c| !c.is_empty()) else {
            s.operands.push(a.clone()); // an operand; GNU's getopt permutes
            continue;
        };
        let mut k = 0;
        while k < cluster.len() {
            let c = cluster[k] as char;
            if c.is_ascii_digit() {
                // `tail.c`'s `case '0'…'9'`: a digit of the optstring that is not the
                // obsolete first argument. `error (EXIT_FAILURE, 0, …)`: no `Try` line.
                s.stopped = Some(Stop::Refused(format!(
                    "option used in invalid context -- {c}"
                )));
                return s;
            }
            match table.short(c) {
                None => {
                    s.stopped = Some(Stop::Usage(format!("invalid option -- '{c}'")));
                    return s;
                }
                Some(ValueKind::None) => {
                    if !apply_short(&mut s, c, None) {
                        return s;
                    }
                    k += 1;
                }
                Some(ValueKind::Required | ValueKind::Optional) => {
                    let value: &[u8] = if k + 1 < cluster.len() {
                        // `-c5`, and `-c=5` is the value `=5` exactly as glibc reads it
                        &cluster[k + 1..]
                    } else if i < args.len() {
                        let v = args[i].as_encoded_bytes();
                        i += 1;
                        v
                    } else {
                        s.stopped =
                            Some(Stop::Usage(format!("option requires an argument -- '{c}'")));
                        return s;
                    };
                    if !apply_short(&mut s, c, Some(value)) {
                        return s;
                    }
                    break;
                }
            }
        }
    }
    s
}

/// A no-value option reached by its long name; false ends the loop.
fn apply_long_flag(s: &mut Scan, long: &str) -> bool {
    use options::*;
    match long {
        QUIET | SILENT => {
            s.quiet = true;
            s.verbose = false;
        }
        VERBOSE => {
            s.verbose = true;
            s.quiet = false;
        }
        ZERO => s.zero = true,
        RETRY => s.retry = true,
        DISABLE_INOTIFY | INOTIFY_GNU => s.inotify_off = true,
        PRESUME_GNU | PRESUME_INPUT_PIPE => s.presume = true,
        // `--follow` with no argument: `follow_mode = DEFAULT_FOLLOW_MODE` (tail.c:2173),
        // which is `Follow_descriptor` (tail.c:85).
        FOLLOW => s.follow = Follow::Descriptor,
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

/// A value-taking option reached by its long name.
fn apply_long_value(s: &mut Scan, long: &str, value: &[u8], cut: bool) -> bool {
    use options::*;
    match long {
        BYTES => apply_count(s, Which::Bytes, value),
        LINES => apply_count(s, Which::Lines, value),
        SLEEP_INT => apply_sleep(s, value),
        PID => apply_pid(s, value),
        // The *option* is out of scope and refused (spec card §3, 08 §2) — but
        // the loop checks the *value* first (`case MAX_UNCHANGED_STATS_OPTION`,
        // 2183-2188 → `xdectoumax (…, "", _("invalid maximum number of unchanged
        // stats between opens"), 0)` → `lib/xdectoint.c:66-73`, `error (EXIT_FAILURE,
        // …)`): a bad N is answered with GNU's message in either mode; a good
        // one is refused as §3 requires, or — on a cut, where GNU's loop says
        // nothing at this argument — kept, so the core's getopt error answers.
        MAX_UNCHANGED_STATS => apply_max_unchanged(s, value, cut),
        FOLLOW => apply_follow(s, value),
        _ => true,
    }
}

/// The same for a short option, with its value when the option takes one.
fn apply_short(s: &mut Scan, c: char, value: Option<&[u8]>) -> bool {
    match c {
        'c' => apply_count(s, Which::Bytes, value.unwrap_or_default()),
        'n' => apply_count(s, Which::Lines, value.unwrap_or_default()),
        's' => apply_sleep(s, value.unwrap_or_default()),
        'f' => {
            // `case 'f'` (tail.c:2167-2175): `forever = true`, and with no argument
            // `follow_mode = DEFAULT_FOLLOW_MODE` = descriptor.
            s.follow = Follow::Descriptor;
            true
        }
        'F' => {
            // `case 'F'` (tail.c:2147-2151): `--follow=name --retry`.
            s.follow = Follow::Name;
            s.retry = true;
            true
        }
        'q' => {
            s.quiet = true;
            s.verbose = false;
            true
        }
        'v' => {
            s.verbose = true;
            s.quiet = false;
            true
        }
        'z' => {
            s.zero = true;
            true
        }
        // Declared only so the obsolete reading can happen (see `command`); outside it
        // they are GNU's invalid options.
        'b' | 'l' => {
            s.stopped = Some(Stop::Usage(format!("invalid option -- '{c}'")));
            false
        }
        _ => true,
    }
}

/// An option the spec card leaves to another milestone (§3): listed in `--help`,
/// refused here (08 §2).
fn unsupported(s: &mut Scan, opt: &str) -> bool {
    s.stopped = Some(Stop::Usage(UsageError::unsupported(opt).message));
    false
}

/// The count given to `-c` or `-n`: GNU's message names the option.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Which {
    Bytes,
    Lines,
}

/// Assigns a count, exactly where GNU does: the last of `-c`/`-n` wins, and a rejected
/// value ends the run there and then.
fn apply_count(s: &mut Scan, which: Which, value: &[u8]) -> bool {
    // `tail.c`: `if (*optarg == '+') from_start = true; else if (*optarg == '-')
    // ++optarg;` — the `+` stays in front of the number, the `-` is dropped.
    // `parse_gnu_count` strips the same single sign, and the message quotes what the size
    // parser was given — so the stripped `-` is not in it.
    let quoted = value.strip_prefix(b"-").unwrap_or(value);
    // A non-UTF-8 argument cannot be a count; the empty string says so in the right words.
    let text = std::str::from_utf8(value).unwrap_or("");
    match parse_gnu_count(text) {
        Ok(c) => {
            // A leading `-` on a tail count means the same as nothing (`tail -n -5` is the
            // last 5 lines), measured with `cargo xtask gnu-run tail -- -n -5 f`.
            // A `+` is sticky: `tail.c` sets `from_start = true` and nothing clears it, so
            // `tail -n +2 -c 2K f` is `-c +2K` (measured: it starts at byte 2048).
            if matches!(c.sign, Sign::Plus) {
                s.from_start = true;
            }
            s.mode = match (which, s.from_start) {
                (Which::Bytes, true) => Mode::FromStartBytes(c.value),
                (Which::Bytes, false) => Mode::LastBytes(c.value),
                (Which::Lines, true) => Mode::FromStartLines(c.value),
                (Which::Lines, false) => Mode::LastLines(c.value),
            };
            true
        }
        Err(e) => {
            s.stopped = Some(Stop::Refused(refused_count(which, quoted, e)));
            false
        }
    }
}

/// GNU's whole message for a rejected count: the option's name, the argument as the size
/// parser saw it, and the errno text when there is one.
fn refused_count(which: Which, value: &[u8], e: GnuParseError) -> String {
    let name = match which {
        Which::Bytes => "bytes",
        Which::Lines => "lines",
    };
    errno_message(
        &format!("invalid number of {name}"),
        &gnu_quote(value),
        (e == GnuParseError::Overflow).then(|| e.to_string()),
    )
}

/// `errno_message` puts together `<what>: ‘<arg>’` and, when the reference had an errno,
/// `: <strerror>` — the shape of every `xdectoumax`/`xstrtod` diagnostic in `tail.c`.
fn errno_message(what: &str, quoted: &str, errno_text: Option<String>) -> String {
    let mut m = format!("{what}: {quoted}");
    if let Some(t) = errno_text {
        m.push_str(": ");
        m.push_str(&t);
    }
    m
}

/// GNU's `quote (optarg)`: shell quoting with the locale's ‘…’ quoting (the reference
/// container's `LC_ALL=C.UTF-8`), on the argument's bytes.
fn gnu_quote(value: &[u8]) -> String {
    quote_name(
        crate::platform::os_from_bytes(value).as_os_str(),
        QuoteStyle::Locale,
    )
}

/// `--follow=NAME|DESCRIPTOR` (`case 'f': case LONG_FOLLOW_OPTION:`, tail.c:2167-2177):
/// `XARGMATCH ("--follow", optarg, follow_mode_string, follow_mode_map)`, and
/// `follow_mode_string` is `{"descriptor", "name"}` (tail.c:104-107). gnulib's
/// `xargmatch` takes an exact match or a **unique prefix** of exactly one name,
/// case-sensitively; nothing matching is `invalid argument`, more than one is `ambiguous
/// argument`, and both print the value list and exit 1. Measured: `--follow=d` and
/// `--follow=na` are accepted, `--follow=NAME`, `--follow=bad` and `--follow=` (the empty
/// string is a prefix of both names) are refused.
fn apply_follow(s: &mut Scan, value: &[u8]) -> bool {
    use options::FOLLOW;
    const NAMES: [&str; 2] = ["descriptor", "name"];
    let text = std::str::from_utf8(value).unwrap_or("\u{0}"); // never matches a name
    let hits: Vec<&str> = NAMES.into_iter().filter(|n| n.starts_with(text)).collect();
    let what = match hits.as_slice() {
        [_] => {
            s.follow = if hits[0] == "name" {
                Follow::Name
            } else {
                Follow::Descriptor
            };
            return true;
        }
        [] => "invalid argument",
        _ => "ambiguous argument",
    };
    let mut msg = format!(
        "{what} {} for {}\nValid arguments are:",
        gnu_quote(value),
        gnu_quote(format!("--{FOLLOW}").as_bytes())
    );
    for n in NAMES {
        msg.push_str(&format!("\n  - {}", gnu_quote(n.as_bytes())));
    }
    s.stopped = Some(Stop::Usage(msg));
    false
}

/// `-s N` / `--sleep-interval=N`: `tail.c`'s `xstrtod (optarg, NULL, &s, cl_strtod) &&
/// 0 <= s`, else `invalid number of seconds: ‘N’` and exit 1.
fn apply_sleep(s: &mut Scan, value: &[u8]) -> bool {
    match c_double(std::str::from_utf8(value).unwrap_or("")) {
        Some(v) if v >= 0.0 => {
            s.sleep = Some(v);
            true
        }
        _ => {
            s.stopped = Some(Stop::Refused(errno_message(
                "invalid number of seconds",
                &gnu_quote(value),
                None,
            )));
            false
        }
    }
}

/// `strtod` in the C locale as `xstrtod` requires it: the whole string is a number.
/// `inf`/`nan` spellings are not accepted here (nothing in GNU's or uutils' tests uses
/// them; NOTES.md records it). An exponent that carries no digits is not part of the
/// number, so `1e` is not a number at all.
/// The non-finite spellings C's `strtod` accepts. Returns the value and how many bytes
/// were read, so that a trailing `garbage` is still visible to the caller.
fn c_special(b: &[u8]) -> Option<(usize, f64)> {
    let has = |w: &str| b.len() >= w.len() && b[..w.len()].eq_ignore_ascii_case(w.as_bytes());
    if has("infinity") {
        return Some((8, f64::INFINITY));
    }
    if has("inf") {
        return Some((3, f64::INFINITY));
    }
    if has("nan") {
        let mut n = 3;
        if b.get(3) == Some(&b'(') {
            let close = 4 + b[4..].iter().position(|c| *c == b')')?;
            if close + 1 > b.len() {
                return None;
            }
            n = close + 1;
        }
        return Some((n, f64::NAN));
    }
    None
}

fn c_double(text: &str) -> Option<f64> {
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r') {
        i += 1;
    }
    let start = i; // the number, sign included, starts here
    if matches!(b.get(i), Some(b'+') | Some(b'-')) {
        i += 1;
    }
    let neg = b.get(start) == Some(&b'-');
    // C99 `strtod` also reads `inf`, `infinity` and `nan`, case-insensitively, with an
    // optional parenthesised sequence after `nan` — and that is what GNU's `xstrtod` uses
    // for `-s` (tail.c:2300-2306). Measured against GNU 9.4: `inf`, `INF` and `infinity`
    // are accepted and the run follows; `-inf` and both `nan` spellings are refused with
    // the same message — `-inf` by `0 <= sleep_interval`, `nan` because `xstrtod` rejects
    // NaN — and so is anything that only starts such a word (`in`, `nan(1)`, `5inf`).
    if let Some((n, v)) = c_special(b.get(i..).unwrap_or(&[])) {
        if i + n != b.len() {
            return None;
        }
        return Some(if neg { -v } else { v });
    }
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    let mut digits = i - start;
    if b.get(i) == Some(&b'.') {
        i += 1;
        let fs = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        digits += i - fs;
    }
    if digits == 0 {
        return None;
    }
    if matches!(b.get(i), Some(b'e') | Some(b'E')) {
        let save = i;
        i += 1;
        if matches!(b.get(i), Some(b'+') | Some(b'-')) {
            i += 1;
        }
        let es = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if es == i {
            i = save;
        }
    }
    if i != b.len() {
        return None;
    }
    // The number is ASCII, so the byte offset is a char boundary; its own sign is part of
    // what `strtof` reads.
    let body = text.get(start..i)?;
    body.parse::<f64>().ok()
}

/// `PID_T_MAX` in `tail.c` (`xdectoumax`'s upper bound; `pid_t` is `int` on Linux).
const PID_T_MAX: u64 = i32::MAX as u64;

/// `--pid=PID`: `xdectoumax (optarg, 0, PID_T_MAX, "", _("invalid PID"), 0)` — no
/// suffixes, `0…INT_MAX`, and an out-of-range value carries the errno text.
fn apply_pid(s: &mut Scan, value: &[u8]) -> bool {
    let text = std::str::from_utf8(value).unwrap_or("");
    let over = match gnu::parse_gnu_size_with(text, "") {
        // `xdectoumax (optarg, 0, PID_T_MAX, …)`: pid_t is `int` on Linux.
        Ok(v) if v <= PID_T_MAX => {
            s.pid = v as u32;
            return true;
        }
        Ok(_) => true,
        Err(GnuParseError::Overflow) => true,
        Err(_) => false,
    };
    s.stopped = Some(Stop::Refused(errno_message(
        "invalid PID",
        &gnu_quote(value),
        over.then(|| GnuParseError::Overflow.to_string()),
    )));
    false
}

/// `--max-unchanged-stats=N` on a cut only (see `apply_long_value`): `xdectoumax
/// (optarg, 0, UINTMAX_MAX, "", _("invalid maximum number of unchanged stats between
/// opens"), 0)` (tail.c:2186-2187) — no suffixes, `0…UINTMAX_MAX` (`uintmax_t` on
/// Linux: no bound below `u64::MAX`; an out-of-range value carries the errno text,
/// as with `--pid`). The value has no effect here (the option is §3); only its
/// shape is the reference's, and only the cut needs it.
/// `--max-unchanged-stats=N`: `xdectoumax (optarg, 0, UINTMAX_MAX, "", _("invalid
/// maximum number of unchanged stats between opens"), 0)` (tail.c:2186-2187) — no
/// suffixes, `0…UINTMAX_MAX` (`uintmax_t` on Linux: no bound below `u64::MAX`;
/// an out-of-range value carries the errno text, as with `--pid`). The value has
/// no effect here (the option itself is §3); a bad N is answered with GNU's
/// message where the loop says it — in both modes — and a good one is refused
/// as an option, except on a cut (see `apply_long_value`).
fn apply_max_unchanged(s: &mut Scan, value: &[u8], cut: bool) -> bool {
    use options::MAX_UNCHANGED_STATS;
    let text = std::str::from_utf8(value).unwrap_or("");
    match gnu::parse_gnu_size_with(text, "") {
        // `max_n_unchanged_stats_between_opens` would be set; the option stays
        // out of scope (§3): refused when the arguments are complete — and on a
        // cut only skipped, where the core's own getopt error is the answer.
        Ok(_) => {
            if cut {
                true
            } else {
                unsupported(s, &format!("--{MAX_UNCHANGED_STATS}"))
            }
        }
        Err(GnuParseError::Overflow) => {
            s.stopped = Some(Stop::Refused(errno_message(
                "invalid maximum number of unchanged stats between opens",
                &gnu_quote(value),
                Some(GnuParseError::Overflow.to_string()),
            )));
            false
        }
        Err(_) => {
            s.stopped = Some(Stop::Refused(errno_message(
                "invalid maximum number of unchanged stats between opens",
                &gnu_quote(value),
                None,
            )));
            false
        }
    }
}

/// The getopt model of `command()`, built once per process. The replay in `scan` looks
/// every option up in it; the table is pure data (no per-run state), so building it per
/// run was one `clap::Command` construction and clone per command — 60 µs of the 830 µs
/// a `tail -n 10 /dev/null` start costs in the reference container (measured with
/// hyperfine, G10), and `04 §7` forbids only `static mut`.
fn opt_table() -> &'static OptTable {
    static TABLE: std::sync::OnceLock<OptTable> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| OptTable::new(&command()))
}

pub fn parse(m: &ArgMatches, c: &ParseCtx) -> Result<TailArgs, UsageError> {
    // The values come from the replay below, not from clap (see the note above).
    let _ = m;
    let table = opt_table();
    // `tail.c` tries the obsolete form first, for the first argument only, and only in the
    // shapes `parse_obsolete_option` accepts; expanding it into the options it stands for
    // lets the same loop read the values and answer the same errors.
    //
    // Never on a cut (`options_cut`, api-0.80): the shape guard (`tail.c:2062-2066`)
    // only holds when every other argument is a plain file or `--` — and a run is
    // cut only when a *getopt error* is among the arguments, which no shape allows.
    // So the cut arguments are read as ordinary options: `tail -5 -c` answers GNU's
    // `option used in invalid context -- 5`, the digit reached inside the loop
    // (`tail.c:2228-2231`), as measured.
    let mut expanded: Vec<OsString> = Vec::new();
    if !c.options_cut && upstream::parse::obsolete_shape(&c.args) {
        match upstream::parse::parse_obsolete(&c.args[0]) {
            upstream::parse::Obsolete::No => {}
            upstream::parse::Obsolete::TooBig => {
                // `error (EXIT_FAILURE, errno, "%s: %s", _("invalid number"), quote
                // (argv[1]))`, errno ERANGE.
                return Ok(refused_args(&errno_message(
                    "invalid number",
                    &gnu_quote(c.args[0].as_encoded_bytes()),
                    Some("Numerical result out of range".into()),
                )));
            }
            upstream::parse::Obsolete::Options(o) => {
                expanded.extend(o);
                expanded.extend_from_slice(&c.args[1..]);
            }
        }
    }
    let args: &[OsString] = if expanded.is_empty() {
        &c.args
    } else {
        &expanded
    };
    let s = scan(args, table, c.options_cut);
    if let Some(stop) = s.stopped {
        return match stop {
            Stop::Usage(msg) => Err(UsageError::new(msg)),
            // A diagnostic from inside the option loop: not a usage error — the reference
            // prints one message and exits 1, with nothing read and no `Try` line.
            //
            // On a cut `run` is never reached, and `tail.c` printed this diagnostic
            // from inside `parse_options` itself — `error (EXIT_FAILURE, …)`: counts
            // 2155-2165, `-s` 2206-2213, `--pid` 2194-2196, a digit 2228-2231 — so
            // the message for the arguments before the failing one is returned here,
            // with GNU's exit code and no `Try` line (04 §2, "Value errors before a
            // later getopt error").
            Stop::Refused(msg) if c.options_cut => Err(UsageError::fatal(msg, 1)),
            Stop::Refused(msg) => Ok(refused_args(&msg)),
        };
    }
    // Everything `tail.c` checks *after* its option loop — the warnings that end
    // `parse_options` (2236-2256), the operand list (`main`, 2332-2341: no operand
    // is stdin, never an error, extra operands are fine), `cannot follow '-' by
    // name` (2357-2358), "don't read anything" (2379-2380) and the header
    // decision (2386-2389) — is after getopt: on a cut the answer is `Ok` and the
    // core's own getopt error is printed (the returned value is dropped,
    // `registry.rs:229-231`). Only `cannot follow '-' by name` can report anything
    // fatal there; `run` prints it, from the decision `parse` records below — and a
    // cut takes no such decision.
    let name_required = !c.options_cut && follows_name_without_a_name(&s);
    Ok(TailArgs {
        // `tail.c`: `if (from_start) { if (n_units) --n_units; }`, so `-n +0` and `-n +1`
        // skip nothing and `-n +2` skips one line.
        mode: s.mode.adjusted(),
        quiet: s.quiet,
        verbose: s.verbose,
        zero: s.zero,
        follow: s.follow,
        retry: s.retry,
        pid: s.pid,
        sleep_interval: s.sleep,
        presume_input_pipe: s.presume,
        disable_inotify: s.inotify_off,
        operands: s.operands,
        display: s.display,
        error: None,
        name_required,
    })
}

/// `tail.c:2357-2358` — `if (found_hyphen && follow_mode == Follow_name)`: `main`'s
/// check over the operands after the option loop ("when following by name, there
/// must be a name"). For this applet it is the only post-loop check of 04 §2's
/// list that can report anything fatal ("options that conflict", "after argc/
/// optind"); `run` says it before anything is opened, from the decision recorded
/// here, and `parse` takes no such decision on a cut.
fn follows_name_without_a_name(s: &Scan) -> bool {
    s.follow == Follow::Name && (s.operands.is_empty() || s.operands.iter().any(|o| o == "-"))
}

/// The arguments of a run that printed one diagnostic from the option loop and reads
/// nothing (exit 1, no `Try` line).
fn refused_args(message: &str) -> TailArgs {
    TailArgs {
        mode: Mode::default(),
        quiet: false,
        verbose: false,
        zero: false,
        follow: Follow::Off,
        retry: false,
        pid: 0,
        sleep_interval: None,
        presume_input_pipe: false,
        disable_inotify: false,
        operands: Vec::new(),
        display: None,
        error: Some(message.to_string()),
        name_required: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the core does: the getopt model first, then clap, then `parse` with the raw
    /// arguments in `ParseCtx`.
    fn parsed(argv: &[&str]) -> Result<TailArgs, String> {
        let c = command();
        let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
        OptTable::new(&c)
            .validate(&raw)
            .map_err(|m| m.to_string())?;
        match c.try_get_matches_from(std::iter::once("tail").chain(argv.iter().copied())) {
            Ok(m) => {
                let ctx = ParseCtx {
                    prog: "tail".into(),
                    args: raw,
                    ..Default::default()
                };
                parse(&m, &ctx).map_err(|e| e.message)
            }
            Err(e) => Err(e.to_string()),
        }
    }

    fn a(argv: &[&str]) -> TailArgs {
        parsed(argv).expect("parses")
    }

    fn m(argv: &[&str]) -> Mode {
        a(argv).mode
    }

    /// A diagnostic printed inside the option loop (exit 1, no `Try` line).
    fn refused(argv: &[&str]) -> Option<String> {
        a(argv).error
    }

    #[test]
    fn defaults_are_ten_lines_of_stdin() {
        let x = a(&[]);
        assert_eq!(x.mode, Mode::LastLines(10));
        assert!(!x.quiet && !x.verbose && !x.zero && !x.retry);
        assert!(!x.presume_input_pipe && !x.disable_inotify);
        assert_eq!(x.pid, 0);
        assert!(x.sleep_interval.is_none());
        assert!(x.operands.is_empty());
        assert_eq!(x.error, None);
    }

    #[test]
    fn lines_and_bytes() {
        assert_eq!(m(&["-n", "3"]), Mode::LastLines(3));
        assert_eq!(m(&["--lines", "3"]), Mode::LastLines(3));
        assert_eq!(m(&["--lines=3"]), Mode::LastLines(3));
        assert_eq!(m(&["-n3"]), Mode::LastLines(3));
        assert_eq!(m(&["-c", "4"]), Mode::LastBytes(4));
        assert_eq!(m(&["-c4"]), Mode::LastBytes(4));
        assert_eq!(m(&["--byt=2"]), Mode::LastBytes(2), "abbreviations");
        assert_eq!(m(&["-n", "+2"]), Mode::FromStartLines(1));
        assert_eq!(m(&["--lines=+0"]), Mode::FromStartLines(0));
    }

    /// `tail.c:2155-2167`: `if (*optarg == '+') from_start = true;` and nothing resets it,
    /// so a later count without `+` keeps counting from the start — only the unit and the
    /// number change. The vectors are the reviewer's fuzzer's (a class of ~25 in 1500);
    /// all recorded from the reference: `cargo xtask gnu-run tail -- <vector>`.
    #[test]
    fn from_start_is_sticky() {
        // a `+` in any count, in either unit, turns the later ones around
        assert_eq!(m(&["-n", "+2", "-c", "2K"]), Mode::FromStartBytes(2047));
        assert_eq!(m(&["-c", "+1", "-n", "3"]), Mode::FromStartLines(2));
        assert_eq!(
            m(&["--lines=+5", "--lines=9999"]),
            Mode::FromStartLines(9998)
        );
        // `+0` sets the flag too; `-n1` then takes the number, still from the start, and
        // `+0`/`+1` both skip nothing.
        assert_eq!(m(&["-n", "+0", "-n1"]), Mode::FromStartLines(0));
        assert_eq!(m(&["-n", "2", "-c", "+3"]), Mode::FromStartBytes(2));
        // the obsolete form sets it once, before the loop (tail.c:2128-2130) — but the
        // form needs one argument, a plain file, or `--` (tail.c:2062-2066), so nothing
        // but operands can follow it and it cannot be mixed with -n/-c.
        assert_eq!(m(&["+3c", "f"]), Mode::FromStartBytes(2));
        assert_eq!(m(&["+3", "--", "f"]), Mode::FromStartLines(2));
        // with an option after it, the first argument is an operand, not the obsolete
        // form: `cargo xtask gnu-run tail -- +3c -n 2` reads +3c as a file name.
        assert_eq!(m(&["+3c", "-n", "2"]), Mode::LastLines(2));
        // and a plain `-NUM` obsolete form does not set it
        assert_eq!(m(&["-3c", "f"]), Mode::LastBytes(3));
        assert_eq!(m(&["-c", "+3"]), Mode::FromStartBytes(2));
        assert_eq!(m(&["-c", "+1"]), Mode::FromStartBytes(0));
        // a leading `-` on a tail count means the same as nothing (measured)
        assert_eq!(m(&["-n", "-5"]), Mode::LastLines(5));
        assert_eq!(m(&["-c", "-3"]), Mode::LastBytes(3));
        // the last of -c/-n wins, as in `tail.c`
        assert_eq!(m(&["-n", "3", "-c", "4"]), Mode::LastBytes(4));
        assert_eq!(m(&["-c", "4", "-n", "3"]), Mode::LastLines(3));
        assert_eq!(m(&["-n", "0"]), Mode::LastLines(0));
        assert_eq!(m(&["-c", "0"]), Mode::LastBytes(0));
        assert_eq!(m(&["-n", "1", "-c", "1", "-n", "5"]), Mode::LastLines(5));
    }

    #[test]
    fn suffixes_are_gnu_suffixes() {
        assert_eq!(m(&["-c", "1K"]), Mode::LastBytes(1024));
        assert_eq!(m(&["-c", "1kB"]), Mode::LastBytes(1000));
        assert_eq!(m(&["-c", "1b"]), Mode::LastBytes(512));
        assert_eq!(m(&["-n", "010"]), Mode::LastLines(10), "not octal");
        assert_eq!(m(&["-c", "- 3"]), Mode::LastBytes(3));
        assert_eq!(m(&["-c", " +2"]), Mode::LastBytes(2));
        assert_eq!(
            m(&["-c", "18446744073709551615"]),
            Mode::LastBytes(u64::MAX)
        );
        assert_eq!(
            m(&["-n", "18446744073709551615"]),
            Mode::LastLines(u64::MAX)
        );
    }

    #[test]
    fn headers_and_delimiter() {
        assert!(a(&["-q"]).quiet);
        assert!(a(&["--quiet"]).quiet);
        assert!(a(&["--silent"]).quiet);
        assert!(a(&["-v"]).verbose);
        assert!(a(&["-q", "-v"]).verbose && !a(&["-q", "-v"]).quiet);
        assert!(!a(&["-v", "-q"]).verbose);
        assert!(a(&["-z"]).zero);
        assert!(a(&["-qv"]).verbose && !a(&["-qv"]).quiet);
        assert_eq!(
            a(&["-n", "1", "-zv", "f"]).operands,
            vec![OsString::from("f")]
        );
    }

    #[test]
    fn operands_are_collected_like_gnu_getopt() {
        assert_eq!(
            a(&["a", "-n", "2", "b", "-", "--", "-x"]).operands,
            vec![
                OsString::from("a"),
                OsString::from("b"),
                OsString::from("-"),
                OsString::from("-x")
            ],
            "GNU permutes options past operands, and `--` ends the options"
        );
        assert_eq!(a(&["--"]).operands, Vec::<OsString>::new());
    }

    #[test]
    fn obsolete_forms() {
        assert_eq!(m(&["-5"]), Mode::LastLines(5));
        assert_eq!(m(&["-5", "f"]), Mode::LastLines(5));
        assert_eq!(m(&["-0"]), Mode::LastLines(0));
        assert_eq!(m(&["+5", "f"]), Mode::FromStartLines(4));
        assert_eq!(m(&["+1"]), Mode::FromStartLines(0));
        assert_eq!(m(&["+"]), Mode::FromStartLines(9));
        assert_eq!(m(&["-2c", "f"]), Mode::LastBytes(2));
        assert_eq!(m(&["+2c", "f"]), Mode::FromStartBytes(1));
        // `tail.c` hands the digits *with* the b to xstrtoumax, so -2b is 1024 bytes
        assert_eq!(m(&["-2b", "f"]), Mode::LastBytes(1024));
        assert_eq!(m(&["-b", "f"]), Mode::LastBytes(5120));
        assert_eq!(m(&["-l", "f"]), Mode::LastLines(10));
        assert_eq!(m(&["-00005"]), Mode::LastLines(5));
        // an obsolete `-…f` is follow (tail.c:2100-2115): `-5f` is `-f -n 5`
        let x = a(&["-5f", "f"]);
        assert_eq!(x.follow, Follow::Descriptor);
        assert_eq!(x.mode, Mode::LastLines(5));
        assert_eq!(a(&["+1f", "f"]).follow, Follow::Descriptor);
    }

    #[test]
    fn obsolete_only_in_the_shapes_tail_c_allows() {
        for (argv, want) in [
            (vec!["-5", "f", "g"], "option used in invalid context -- 5"),
            // With `OPTIONS_IN_ORDER` (api-0.80) the core cuts the arguments at the
            // first getopt error and asks `parse()` about the ones before it, so the
            // digit of `-5` reaches the applet first and its message wins — GNU's
            // answer (measured; `in_loop_errors_win_over_a_later_getopt_error` and
            // `a_cut_never_reads_the_obsolete_form` below pin it through the
            // core). Through `parsed` (no cut) the model's message is still what
            // `validate` returns; the row is kept where the cut belongs to it.
            (vec!["-n", "2", "-1"], "option used in invalid context -- 1"),
            (vec!["f", "-1"], "option used in invalid context -- 1"),
            (vec!["-5n", "f"], "option used in invalid context -- 5"),
            (vec!["-10ff", "f"], "option used in invalid context -- 1"),
            (vec!["-1x", "f"], "option used in invalid context -- 1"),
            (vec!["-k", "f"], "invalid option -- 'k'"),
        ] {
            assert_eq!(msg(&argv).as_str(), want, "{argv:?}");
        }
        // `+5` with two operands is not the obsolete form: it is an operand (measured:
        // GNU reads `+5` as a file name and says `cannot open '+5' for reading`).
        assert_eq!(
            a(&["+5", "f", "g"]).operands,
            vec![
                OsString::from("+5"),
                OsString::from("f"),
                OsString::from("g")
            ]
        );
        assert_eq!(m(&["-10", "--", "f"]), Mode::LastLines(10));
        assert_eq!(m(&["-5", "-"]), Mode::LastLines(5));
    }

    /// The message either way: a `UsageError`'s text, or the option loop's own
    /// diagnostic (which is not a usage error and gets no `Try` line).
    fn msg(argv: &[&str]) -> String {
        match parsed(argv) {
            Ok(a) => a.error.expect("a diagnostic"),
            Err(m) => m,
        }
    }

    /// What the core does for an applet with `OPTIONS_IN_ORDER` (`registry.rs:217-234`):
    /// `OptTable::check_at` runs first; when it fails at argument *k*, `parse()` is
    /// called on the arguments before *k* with `options_cut = true` — an `Err` it
    /// returns there is the message the user sees, an `Ok` means the core prints its
    /// own getopt error (and the value is dropped, `registry.rs:229-231`). Without a
    /// model error `parse()` sees every argument and `options_cut` is false. Returns
    /// the `UsageError` the user sees (the applet's own, or the core's — `usage()`
    /// renders that with the `Try` line, code `USAGE_EXIT`), or the arguments when
    /// the run goes on.
    fn core_parse(argv: &[&str]) -> Result<TailArgs, UsageError> {
        let cmd = command();
        let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
        let (args, cut, model): (Vec<OsString>, bool, std::string::String) =
            match OptTable::new(&cmd).check_at(&raw) {
                Ok(keep) => (raw[..keep.min(raw.len())].to_vec(), false, "".to_string()),
                Err((at, message)) => (raw[..at].to_vec(), true, message),
            };
        let ctx = ParseCtx {
            prog: "tail".into(),
            args,
            options_cut: cut,
            ..Default::default()
        };
        if let Ok(m) = cmd.try_get_matches_from(
            std::iter::once(OsString::from("tail")).chain(ctx.args.iter().cloned()),
        ) {
            match parse(&m, &ctx) {
                Err(e) => return Err(e),
                Ok(a) if !cut => return Ok(a),
                Ok(_) => {}
            }
        }
        // A prefix clap refuses has no such error to give (`registry.rs:224-233`), and
        // an `Ok` on a cut ends in the core's own getopt message.
        Err(UsageError::new(model))
    }

    /// The message the user sees for `argv`: `core_parse`'s `Err`, or — when the
    /// run goes on — the option loop's own record.
    fn core_msg(argv: &[&str]) -> String {
        match core_parse(argv) {
            Err(e) => e.message,
            Ok(a) => a.error.expect("a diagnostic"),
        }
    }

    /// `parse` with `options_cut` set, exactly as the core calls it on the cut
    /// arguments (`registry.rs:224-231`): clap on the prefix, then the raw prefix.
    fn cut_parse(argv: &[&str]) -> Result<TailArgs, UsageError> {
        let cmd = command();
        let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
        let m = cmd
            .try_get_matches_from(
                std::iter::once(OsString::from("tail")).chain(raw.iter().cloned()),
            )
            .expect("a cut is clap-valid");
        parse(
            &m,
            &ParseCtx {
                prog: "tail".into(),
                args: raw,
                options_cut: true,
                ..Default::default()
            },
        )
    }

    #[test]
    fn oversized_obsolete_number() {
        assert_eq!(
            refused(&["-10000000000000000000000", "f"]).as_deref(),
            Some("invalid number: ‘-10000000000000000000000’: Numerical result out of range")
        );
        assert_eq!(
            refused(&["+99999999999999999999999"]).as_deref(),
            Some("invalid number: ‘+99999999999999999999999’: Numerical result out of range")
        );
    }

    #[test]
    fn refused_counts_have_no_try_line() {
        for (argv, want) in [
            (vec!["-c", "x"], "invalid number of bytes: ‘x’"),
            (vec!["-n", "5x"], "invalid number of lines: ‘5x’"),
            (vec!["-c", "1g"], "invalid number of bytes: ‘1g’"),
            (vec!["-n", "-"], "invalid number of lines: ‘’"),
            (vec!["-c", "--", "f"], "invalid number of bytes: ‘-’"),
            (vec!["-n", "=5"], "invalid number of lines: ‘=5’"),
            (vec!["-c", "++2"], "invalid number of bytes: ‘++2’"),
            (vec!["-c", "+"], "invalid number of bytes: ‘+’"),
            (
                vec!["-c", "1Z"],
                "invalid number of bytes: ‘1Z’: Value too large for defined data type",
            ),
            (
                vec!["-c", "18446744073709551616"],
                "invalid number of bytes: ‘18446744073709551616’: Value too large for defined data type",
            ),
            (
                vec!["-n", "116265256266241262252526"],
                "invalid number of lines: ‘116265256266241262252526’: Value too large for defined data type",
            ),
        ] {
            let got = refused(&argv);
            assert_eq!(got.as_deref(), Some(want), "{argv:?}");
            assert_eq!(a(&argv).mode, Mode::default(), "{argv:?} keeps the default");
        }
    }

    #[test]
    fn sleep_interval_and_pid_values() {
        assert_eq!(a(&["-s", "1.5"]).sleep_interval, Some(1.5));
        assert_eq!(a(&["--sleep-interval", "0"]).sleep_interval, Some(0.0));
        assert_eq!(a(&["-s", "1e3"]).sleep_interval, Some(1000.0));
        assert_eq!(a(&["-s", " 2 "]).sleep_interval, None); // not a number: ‘ 2 ’
        // GNU 9.4 accepts the infinities (`tail -s inf -f f` follows, measured) and
        // refuses `nan` and the negative infinity; `xstrtod` rejects NaN, and
        // `parse_options` requires `0 <= sleep_interval` (tail.c:2300-2306).
        assert_eq!(a(&["-s", "inf"]).sleep_interval, Some(f64::INFINITY));
        assert_eq!(a(&["-s", "INF"]).sleep_interval, Some(f64::INFINITY));
        assert_eq!(a(&["-s", "infinity"]).sleep_interval, Some(f64::INFINITY));
        for (argv, want) in [
            (vec!["-s", "x"], "invalid number of seconds: ‘x’"),
            (vec!["-s", "-1"], "invalid number of seconds: ‘-1’"),
            (vec!["--sleep-interval="], "invalid number of seconds: ‘’"),
            (vec!["-s", "5x"], "invalid number of seconds: ‘5x’"),
            (vec!["-s", "1e"], "invalid number of seconds: ‘1e’"),
            (vec!["-s", "nan"], "invalid number of seconds: ‘nan’"),
            (vec!["-s", "nan(1)"], "invalid number of seconds: ‘nan(1)’"),
            (vec!["-s", "-inf"], "invalid number of seconds: ‘-inf’"),
            (vec!["-s", "in"], "invalid number of seconds: ‘in’"),
        ] {
            assert_eq!(refused(&argv).as_deref(), Some(want), "{argv:?}");
        }
        assert_eq!(a(&["--pid=1"]).pid, 1);
        assert_eq!(a(&["--pid=0"]).pid, 0);
        assert_eq!(a(&["--pid=2147483647"]).pid, 2_147_483_647);
        assert!(a(&["--retry"]).retry);
        for (argv, want) in [
            (vec!["--pid=x"], "invalid PID: ‘x’"),
            (vec!["--pid=-1"], "invalid PID: ‘-1’"),
            (
                vec!["--pid=99999999999999999999"],
                "invalid PID: ‘99999999999999999999’: Value too large for defined data type",
            ),
            (
                vec!["--pid=2147483648"],
                "invalid PID: ‘2147483648’: Value too large for defined data type",
            ),
        ] {
            assert_eq!(refused(&argv).as_deref(), Some(want), "{argv:?}");
        }
    }

    /// `-f`, `--follow[=…]` and `-F` (spec card §2): the mode GNU's `follow_mode` names,
    /// measured against GNU 9.4 in `/tmp` probes and with `cargo xtask gnu-run tail`.
    #[test]
    fn follow_modes() {
        for argv in [
            vec!["-f"],
            vec!["--follow"],
            vec!["--fol"],
            vec!["-f", "f"],
            vec!["-zf"],
        ] {
            assert_eq!(a(&argv).follow, Follow::Descriptor, "{argv:?}");
        }
        for argv in [
            vec!["--follow=name"],
            vec!["--follow=n"],
            vec!["--follow=na"],
        ] {
            assert_eq!(a(&argv).follow, Follow::Name, "{argv:?}");
        }
        // `xargmatch` takes a unique prefix, case-sensitively (measured: `--follow=d` is
        // accepted, `--follow=Descriptor` is refused).
        for argv in [vec!["--follow=descriptor"], vec!["--follow=d"]]
            .into_iter()
            .chain([vec!["-F", "-f"], vec!["--follow=name", "-f"]])
        {
            assert_eq!(a(&argv).follow, Follow::Descriptor, "{argv:?}");
        }
        // `-F` is `--follow=name --retry` (tail.c:2147-2151); a later `-f` changes the
        // mode and keeps `--retry`, which is why it warns (measured: `-F -f` says
        // `warning: --retry only effective for the initial open`).
        let x = a(&["-F"]);
        assert_eq!(x.follow, Follow::Name);
        assert!(x.retry);
        let x = a(&["-F", "-f"]);
        assert_eq!(x.follow, Follow::Descriptor);
        assert!(x.retry);
        // glibc's `optional_argument` takes only an attached value, so `--follow name`
        // follows by descriptor and reads the file `name` (measured).
        let x = a(&["--follow", "name"]);
        assert_eq!(x.follow, Follow::Descriptor);
        assert_eq!(x.operands, vec![OsString::from("name")]);
        assert!(!Follow::Off.on());
        assert!(Follow::Name.on() && Follow::Descriptor.on());
    }

    /// The refusals of `--follow=…` are gnulib's `xargmatch` words, with the value list
    /// and the `Try` line, exit 1 (measured: `--follow=bad`, `--follow=NAME`, and the
    /// empty value, which is a prefix of both names and so *ambiguous*).
    #[test]
    fn follow_values_are_refused_in_gnus_words() {
        const LIST: &str = "\nValid arguments are:\n  - ‘descriptor’\n  - ‘name’";
        for (argv, want) in [
            (
                vec!["--follow=bad", "f"],
                format!("invalid argument ‘bad’ for ‘--follow’{LIST}"),
            ),
            (
                vec!["--follow=NAME"],
                format!("invalid argument ‘NAME’ for ‘--follow’{LIST}"),
            ),
            (
                vec!["--follow="],
                format!("ambiguous argument ‘’ for ‘--follow’{LIST}"),
            ),
        ] {
            assert_eq!(parsed(&argv).unwrap_err(), want, "{argv:?}");
        }
    }

    #[test]
    fn out_of_scope_flags_are_refused() {
        assert_eq!(
            parsed(&["--max-unchanged-stats=5"]).unwrap_err(),
            "option '--max-unchanged-stats' is not supported by gvnix yet"
        );
        assert_eq!(
            parsed(&["--max", "5"]).unwrap_err(),
            "option '--max-unchanged-stats' is not supported by gvnix yet"
        );
    }

    #[test]
    fn hidden_test_hooks_are_accepted() {
        assert!(a(&["---presume-input-pipe"]).presume_input_pipe);
        assert!(a(&["---disable-inotify"]).disable_inotify);
        assert_eq!(
            parsed(&["--presume-input-pipe"]).unwrap_err(),
            "unrecognized option '--presume-input-pipe'"
        );
        assert_eq!(
            parsed(&["--disable-inotify"]).unwrap_err(),
            "unrecognized option '--disable-inotify'"
        );
    }

    #[test]
    fn usage_errors_are_glibc() {
        for (argv, want) in [
            (vec!["-x"], "invalid option -- 'x'"),
            (
                vec!["--definitely-invalid"],
                "unrecognized option '--definitely-invalid'",
            ),
            (
                vec!["--ver"],
                "option '--ver' is ambiguous; possibilities: '--verbose' '--version'",
            ),
            (
                vec!["--s", "1"],
                "option '--s' is ambiguous; possibilities: '--silent' '--sleep-interval'",
            ),
            (vec!["-n"], "option requires an argument -- 'n'"),
            (vec!["--bytes"], "option '--bytes' requires an argument"),
            (
                vec!["--retry=1"],
                "option '--retry' doesn't allow an argument",
            ),
            (vec!["--d"], "unrecognized option '--d'"),
        ] {
            assert_eq!(parsed(&argv).unwrap_err(), want, "{argv:?}");
        }
    }

    #[test]
    fn help_and_version_end_the_option_loop() {
        assert_eq!(a(&["--help"]).display, Some(Display::Help));
        assert_eq!(a(&["--version"]).display, Some(Display::Version));
        assert_eq!(a(&["--help", "-c", "x"]).display, Some(Display::Help));
        // a refused count comes first, as glibc reaches it first
        assert_eq!(
            refused(&["-c", "x", "--help"]).as_deref(),
            Some("invalid number of bytes: ‘x’")
        );
        assert_eq!(a(&["--help"]).operands, Vec::<OsString>::new());
    }

    // ---------------------------------------------------------------- api-0.80
    //
    // `OPTIONS_IN_ORDER` (04 §2, "Value errors before a later getopt error";
    // NOTES.md, "In-loop and post-loop checks"): when the core's getopt check fails
    // at an argument, `parse()` is asked about the ones before it. What `tail.c`
    // checks inside its option loop (`tail.c:2143-2233`) must be answered there;
    // what it checks after the loop (2236-2256, `main`: 2332-2341, 2357-2358,
    // 2379-2380, 2386-2389) must not.
    //

    #[test]
    fn an_in_loop_check_wins_over_a_later_getopt_error() {
        // One line, exit 1, no `Try` line: GNU's `error (EXIT_FAILURE, …)` from
        // inside the loop — counts (2155-2165), `-s` (2206-2213), `--pid`
        // (2194-2196), `--max-unchanged-stats` (2183-2188), a digit (2228-2231).
        for (argv, want) in [
            // a. a bad value, then a value-taking option with no value
            (vec!["-n", "x", "-c"], "invalid number of lines: ‘x’"),
            (vec!["-c", "x", "-n"], "invalid number of bytes: ‘x’"),
            (vec!["-s", "x", "-c"], "invalid number of seconds: ‘x’"),
            (vec!["--pid=x", "-c"], "invalid PID: ‘x’"),
            (
                vec!["--max-unchanged-stats=x", "-c"],
                "invalid maximum number of unchanged stats between opens: ‘x’",
            ),
            (vec!["-5", "-c"], "option used in invalid context -- 5"),
            // b. a bad value, then an unknown short option
            (vec!["-n", "x", "-Q"], "invalid number of lines: ‘x’"),
            (
                vec!["a.txt", "-1", "-Q"],
                "option used in invalid context -- 1",
            ),
            (vec!["--pid=x", "-Q"], "invalid PID: ‘x’"),
            // c. a bad value, then an unknown long option
            (vec!["-c", "x", "--bogus"], "invalid number of bytes: ‘x’"),
            (
                vec!["-s", "5x", "--bogus"],
                "invalid number of seconds: ‘5x’",
            ),
            (
                vec!["--max-unchanged-stats=x", "--bogus"],
                "invalid maximum number of unchanged stats between opens: ‘x’",
            ),
            // the pair behind an operand (getopt permutes, the value is reached first)
            (
                vec!["a.txt", "-n", "x", "-Q"],
                "invalid number of lines: ‘x’",
            ),
        ] {
            let e = core_parse(&argv).expect_err("the applet answers first");
            assert_eq!(e.message, want, "{argv:?}");
            assert_eq!(e.code, Some(1), "{argv:?}");
            assert!(!e.hint, "{argv:?}: GNU prints no Try line for these");
        }
        // `--follow=…` is refused in the loop too (2169-2177 → xargmatch →
        // `usage (EXIT_FAILURE)`): its own value list and the `Try` line, before
        // the core's later getopt error.
        let e = core_parse(&["--follow=bad", "-c"]).expect_err("xargmatch wins");
        assert!(
            e.message
                .starts_with("invalid argument ‘bad’ for ‘--follow’"),
            "{}",
            e.message,
        );
        assert!(
            e.hint,
            "xargmatch ends in `usage (EXIT_FAILURE)`, with the Try line",
        );
        // the bare spelling of a hidden hook: the applet's message, not the model's
        // (`--disable-inotify` is declared by clap, never by `tail.c`'s `long_options`
        // (239-242), which spells it `-disable-inotify`): same order rule, `Try` line.
        let e = core_parse(&["--disable-inotify", "-c"]).expect_err("applet wins");
        assert_eq!(e.message, "unrecognized option '--disable-inotify'");
        assert!(e.hint);
        // Nothing before the failing argument: the core's message, as before.
        assert_eq!(core_msg(&["-Q", "-n", "x"]), "invalid option -- 'Q'");
        assert_eq!(
            core_msg(&["--max-unchanged-stats=5", "-Q"]),
            "invalid option -- 'Q'",
        );
    }

    #[test]
    fn without_a_cut_the_same_value_error_is_carried_to_run() {
        // `options_cut` false changes nothing (04 §2): the diagnostic still travels
        // as `TailArgs.error` and `run` prints it as one record — which is what
        // `tail-err-count-in-option-loop` and the `refused` rows above pin.
        let a = core_parse(&["-c", "x"]).expect("the run goes on");
        assert_eq!(a.error.as_deref(), Some("invalid number of bytes: ‘x’"));
        assert!(!a.name_required);
        let a = core_parse(&["a.txt", "-1"]).expect("the run goes on");
        assert_eq!(
            a.error.as_deref(),
            Some("option used in invalid context -- 1"),
        );
        // `--max-unchanged-stats` without a getopt error: a *bad* N is the loop's
        // value message as a record (2183-2188); the *option* refusal (§3) stays
        // for a good one (`out_of_scope_flags_are_refused` above pins it).
        assert_eq!(
            core_parse(&["--max-unchanged-stats=x"])
                .expect("the run goes on")
                .error
                .as_deref(),
            Some("invalid maximum number of unchanged stats between opens: ‘x’"),
        );
        assert_eq!(
            parsed(&["--max-unchanged-stats=5"]).unwrap_err(),
            "option '--max-unchanged-stats' is not supported by gvnix yet",
        );
    }

    #[test]
    fn a_cut_takes_no_decision_gnu_makes_after_its_loop() {
        // `cannot follow '-' by name` is `main`'s check over the operands
        // (2357-2358): `run` says it from the decision `parse` records, and a
        // cut records no such decision — the user gets the core's getopt error,
        // exactly what GNU's loop produces there.
        let cut_args = cut_parse(&["-F", "-"]).expect("Ok: no post-loop answer on a cut");
        assert!(!cut_args.name_required, "a cut takes no post-loop decision");
        assert!(
            a(&["-F", "-"]).name_required,
            "without a cut, run() reports it",
        );
        assert_eq!(core_msg(&["-F", "-", "-Q"]), "invalid option -- 'Q'");
        // the warnings that end `parse_options` (2236-2256), "don't read anything"
        // (2379-2380) and the header decision (2386-2389): nothing at all is
        // answered before the core's error.
        for (argv, want) in [
            (vec!["--retry", "-Q"], "invalid option -- 'Q'"),
            (vec!["--pid=1", "a.txt", "-Q"], "invalid option -- 'Q'"),
            (vec!["-n", "0", "-Q"], "invalid option -- 'Q'"),
            (
                vec!["--follow=name", "a.txt", "--bogus"],
                "unrecognized option '--bogus'",
            ),
        ] {
            // `core_msg` returns the core's message only when the cut answered
            // `Ok`; had `parse` taken a post-loop decision, its own text would
            // come back instead.
            assert_eq!(core_msg(&argv), want, "{argv:?}: only the core's error");
        }
    }

    #[test]
    fn a_cut_never_reads_the_obsolete_form() {
        // The obsolete form's shape guard (2062-2066) cannot hold while a getopt
        // error is among the arguments, so a cut reads `-5` as the optstring's
        // digit (2228-2231) — GNU's answer, measured both sides
        // (`cargo xtask gnu-run tail -- -5 -x`).
        assert_eq!(
            core_msg(&["-5", "-x"]),
            "option used in invalid context -- 5",
        );
        assert_eq!(
            core_msg(&["-5", "a.txt", "-Q"]),
            "option used in invalid context -- 5",
        );
        // without a cut the form is still read (the rows above and the gnu-diff
        // matrix keep that honest)
        assert_eq!(m(&["-5", "f"]), Mode::LastLines(5));
        assert_eq!(m(&["-5", "-"]), Mode::LastLines(5));
    }
}
