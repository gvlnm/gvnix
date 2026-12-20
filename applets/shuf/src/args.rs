use gvnix_applet_api::getopt::{LongMatch, OptTable, ValueKind};
use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2). `command()` starts from upstream `uu_app()` (08 §1.1),
// with the long options in GNU's `long_opts` order (`shuf.c:98-108`) so an ambiguous
// abbreviation lists the candidates in the reference's order:
//   -e, --echo; -i, --input-range=LO-HI; -n, --head-count=COUNT; -o, --output=FILE;
//   --random-source=FILE; -r, --repeat; -z, --zero-terminated; --help; --version;
//   [FILE] operands.
// GNU's optstring is `"ei:n:o:rz"` (shuf.c:401): no `+`, so glibc permutes operands
// into the option list, and only `i`, `n`, `o` take a value; `--random-source` is the
// `CHAR_MAX + 1` pseudo-short of the same table.
//
// No value is checked by clap: the options are replayed over `ctx.args` by `scan` below,
// because the reference's messages and exit statuses are not clap's. `shuf.c` checks
// `-i`, `-n`, `-o` and `--random-source` *inside* its getopt loop (`error (EXIT_FAILURE,
// ...)`: one line, no `Try '<prog> --help'`, exit 1), and its operand and conflict checks
// *after* it (`error (0, 0, ...); usage (EXIT_FAILURE)`: the message, then the Try line).
// So this applet opts into `OPTIONS_IN_ORDER` (api-0.80, 04 §2) and `parse` splits its
// checks exactly where `shuf.c` does; see `NOTES.md` "In-loop and post-loop checks".
//
// Upstream's `--random-seed` is not a GNU option (nothing like it is in `shuf.c`'s
// `long_opts`), so it is not declared: `gvnix shuf --random-seed x` reaches glibc's
// `unrecognized option '--random-seed'`, as the reference's does.

/// The ids are upstream's (`src/uu/shuf/src/shuf.rs`, `mod options`), except `HELP`/`VERSION`
/// (GNU's `GETOPT_HELP_OPTION_DECL`/`GETOPT_VERSION_OPTION_DECL`), which the core reads
/// as glibc's option-loop exit points (04 §2).
pub const ECHO_ID: &str = "echo";
pub const INPUT_RANGE_ID: &str = "input-range";
pub const HEAD_COUNT_ID: &str = "head-count";
pub const OUTPUT_ID: &str = "output";
pub const RANDOM_SOURCE_ID: &str = "random-source";
pub const REPEAT_ID: &str = "repeat";
pub const ZERO_ID: &str = "zero-terminated";
pub const FILE_OR_ARGS_ID: &str = "file-or-args";
pub const HELP_ID: &str = "help";
pub const VERSION_ID: &str = "version";

/// `--help`/`--version`: glibc prints and exits from inside the option loop, so it wins
/// over everything after it and loses only to an error before it (shuf.c:478-480).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// GNU's `head_lines`: `SIZE_MAX` with no `-n` given, and also for a value that does not
/// fit (shuf.c:449-455 ignores `LONGINT_OVERFLOW`), otherwise the minimum of the values
/// given (shuf.c:451, `head_lines = MIN (head_lines, argval)`).
pub const NO_HEAD_COUNT: u64 = u64::MAX;

#[derive(Clone, Debug)]
pub struct ShufArgs {
    /// `-e, --echo`
    pub echo: bool,
    /// `-i LO-HI`, as `(lo, hi)`; `hi + 1 == lo` is GNU's empty input (`5-4`).
    pub range: Option<(u64, u64)>,
    /// `-n COUNT` (see [`NO_HEAD_COUNT`])
    pub head_count: u64,
    /// `-o, --output`
    pub outfile: Option<OsString>,
    /// `--random-source`
    pub random_source: Option<OsString>,
    /// `-r, --repeat`
    pub repeat: bool,
    /// `-z, --zero-terminated`
    pub zero: bool,
    /// the operands: each `[ARG]` with `-e`, the single `[FILE]` otherwise
    pub operands: Vec<OsString>,
    pub display: Option<Display>,
    /// An option value `shuf.c` refuses inside its loop (shuf.c:412, 440-441, 453,
    /// 460, 466): one message, exit 1, no `Try` line, nothing read — so it is
    /// not a `UsageError`; `run` prints it as an error record. `None` is the normal case.
    pub error: Option<String>,
}

fn flag(id: &'static str, short: char, long: &'static str, help: &'static str) -> Arg {
    Arg::new(id)
        .short(short)
        .long(long)
        .action(ArgAction::SetTrue)
        .help(help)
}

fn valued(
    id: &'static str,
    short: Option<char>,
    long: &'static str,
    value_name: &'static str,
    help: &'static str,
) -> Arg {
    let a = Arg::new(id).long(long).value_name(value_name);
    let a = match short {
        Some(s) => a.short(s),
        None => a,
    };
    a.action(ArgAction::Set)
        // A value is required, as in GNU's optstring `i:n:o:`: that is what makes the
        // core's getopt model answer `option requires an argument -- 'n'` for a bare
        // `-n`, and take `-i -5` as one option whose value is `-5`.
        .num_args(1)
        .allow_hyphen_values(true)
        .value_parser(value_parser!(OsString))
        .help(help)
}

// upstream: src/uu/shuf/src/shuf.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uu_app`),
// adapted: GNU's `long_opts` order and optstring, English help text with no uucore
// localization, `--help`/`--version` long-only and declared as plain flags (GNU rejects
// `-h`/`-V` and prints them from inside the loop), `--random-seed` dropped (not a GNU
// option), `allow_hyphen_values` on the valued options (glibc's hyphen values),
// `args_override_self` (a repeated `-i`, `-o` or `--random-source` is the reference's
// error, answered by the replay below rather than by clap), and no `default_value("-")`
// for the operands (the stage's own input is what the core opens when there is none).
pub fn command() -> clap::Command {
    clap::Command::new("shuf")
        .about("Write a random permutation of the input lines to standard output.")
        .override_usage("shuf [OPTION]... [FILE]")
        .help_template("{usage-heading} {usage}\n\n{about-with-newline}\n{options}\n{after-help}")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .args_override_self(true)
        .infer_long_args(true)
        .arg(flag(ECHO_ID, 'e', "echo", "treat each ARG as an input line"))
        .arg(
            valued(
                INPUT_RANGE_ID,
                Some('i'),
                "input-range",
                "LO-HI",
                "treat the numbers LO through HI as the input lines",
            ),
        )
        .arg(
            valued(
                HEAD_COUNT_ID,
                Some('n'),
                "head-count",
                "COUNT",
                "output at most COUNT lines",
            ),
        )
        .arg(
            valued(
                OUTPUT_ID,
                Some('o'),
                "output",
                "FILE",
                "write result to FILE instead of standard output",
            ),
        )
        .arg(
            valued(
                RANDOM_SOURCE_ID,
                None,
                "random-source",
                "FILE",
                "get random bytes from FILE",
            ),
        )
        .arg(flag(REPEAT_ID, 'r', "repeat", "output lines can repeat"))
        .arg(
            flag(
                ZERO_ID,
                'z',
                "zero-terminated",
                "line delimiter is NUL, not newline",
            ),
        )
        .arg(
            Arg::new(HELP_ID)
                .long("help")
                .action(ArgAction::SetTrue)
                .help("display this help and exit"),
        )
        .arg(
            Arg::new(VERSION_ID)
                .long("version")
                .action(ArgAction::SetTrue)
                .help("output version information and exit"),
        )
        .arg(
            Arg::new(FILE_OR_ARGS_ID)
                .action(ArgAction::Append)
                .num_args(0..)
                .value_parser(value_parser!(OsString)),
        )
        .after_help(
            "With no FILE, or when FILE is -, read standard input.\n\nLO-HI is a range of non-negative integers; LO = HI + 1 is an empty input.\n\nReport bugs to <https://github.com/gvnix/gvnix>.\n",
        )
}

/// The text of `shuf --help` (stdout, exit 0) and of `shuf --version` (G11: every
/// in-scope option is listed; the wording follows GNU's usage and option rows).
pub fn help_text() -> String {
    let mut t = command().render_help().to_string();
    if !t.ends_with("\n") {
        t.push('\n');
    }
    t
}

pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Shuf as gvnix_applet_api::AppletImpl>::META)
}

/// Which of the reference's options the replay reached. One entry per option, so the
/// long and short spellings share the one implementation of each value's parsing.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Opt {
    Range,
    Head,
    Out,
    Rnd,
    Echo,
    Repeat,
    Zero,
    Help,
    Version,
}

/// How the option loop stopped.
enum Stop {
    /// A glibc option error, or one of the reference's checks after its loop: the
    /// `Try 'shuf --help'` line follows, status 1 (shuf.c:480-481, `usage (EXIT_FAILURE)`).
    Usage(String),
    /// A value the reference refuses inside its loop: one message, exit 1, no `Try` line.
    Refused(String),
}

/// The result of the replay: everything `shuf.c` keeps across its option loop.
struct Scan {
    echo: bool,
    input_range: bool,
    range: Option<(u64, u64)>,
    head_lines: u64,
    outfile: Option<OsString>,
    random_source: Option<OsString>,
    repeat: bool,
    zero: bool,
    display: Option<Display>,
    operands: Vec<OsString>,
    stopped: Option<Stop>,
}

/// Which option a full long name is. GNU's `long_opts` order (shuf.c:98-108) is what
/// `command()` declares, so an abbreviation that matches several different options lists
/// them in that order (the core's `OptTable` reads the table in declaration order).
fn opt_of_long(name: String) -> Opt {
    if name == "input-range" {
        return Opt::Range;
    }
    if name == "head-count" {
        return Opt::Head;
    }
    if name == "output" {
        return Opt::Out;
    }
    if name == "random-source" {
        return Opt::Rnd;
    }
    if name == "echo" {
        return Opt::Echo;
    }
    if name == "repeat" {
        return Opt::Repeat;
    }
    if name == "zero-terminated" {
        return Opt::Zero;
    }
    if name == "help" {
        return Opt::Help;
    }
    if name == "version" {
        return Opt::Version;
    }
    // Unreachable: `table` comes from `command()`, which declares exactly these.
    // A range is as harmless a value as any other, and the caller cannot ask for more.
    Opt::Range
}

/// The option a character of a cluster reached (GNU's optstring `ei:n:o:rz`).
fn opt_of_short(c: char) -> Option<Opt> {
    match c {
        'i' => Some(Opt::Range),
        'n' => Some(Opt::Head),
        'o' => Some(Opt::Out),
        'e' => Some(Opt::Echo),
        'r' => Some(Opt::Repeat),
        'z' => Some(Opt::Zero),
        _ => None,
    }
}

/// gnulib's `xstrtoumax (s, p, 10, val, valid_suffixes)` (lib/xstrtol.c:78-246), in the
/// two forms `shuf.c` calls it: with `valid_suffixes = NULL` for `-i`'s LO (shuf.c:415,
/// where trailing text is left where it is and the caller looks for the `-` itself) and
/// with `valid_suffixes = ""` for `-i`'s HI (shuf.c:424) and for `-n` (shuf.c:446),
/// where a trailing character is an error.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Xint {
    Ok,
    Invalid,
    Overflow,
}

/// One `xstrtoumax`: the result, the value, and the index of the first byte it left.
///
/// Optional leading blanks and an optional `+`, then decimal digits; a leading `-` is
/// `LONGINT_INVALID` for an unsigned target (xstrtol.c:92-100); no digits at all is
/// `LONGINT_INVALID` (xstrtol.c:104-112); more than `u64::MAX` is `LONGINT_OVERFLOW`
/// (xstrtol.c:113-118, `strtol`'s `ERANGE`) with the clamped value.
fn xstrtoumax(s: &[u8], any_suffix_allowed: bool) -> (Xint, u64, usize) {
    let mut i = 0;
    while i < s.len()
        && (s[i] == b' '
            || s[i] == b'\t'
            || s[i] == b'\n'
            || s[i] == 11
            || s[i] == 12
            || s[i] == b'\r')
    {
        i += 1;
    }
    if i < s.len() && s[i] == b'-' {
        return (Xint::Invalid, 0, i);
    }
    let digits_at = if i < s.len() && s[i] == b'+' {
        i + 1
    } else {
        i
    };
    let mut value: u64 = 0;
    let mut overflow = false;
    let mut j = digits_at;
    while j < s.len() && s[j] >= b'0' && s[j] <= b'9' {
        let d = u64::from(s[j] - b'0');
        let next = value.checked_mul(10).and_then(|m| m.checked_add(d));
        match next {
            Some(n) => value = n,
            None => {
                overflow = true;
                value = u64::MAX;
            }
        }
        j += 1;
    }
    if j == digits_at {
        return (Xint::Invalid, 0, i);
    }
    if overflow {
        return (Xint::Overflow, u64::MAX, j);
    }
    if !any_suffix_allowed && j < s.len() {
        // xstrtol.c:129-139: `valid_suffixes = ""` matches no character, so a trailing
        // byte is `LONGINT_INVALID_SUFFIX_CHAR`: neither `OK` nor `OVERFLOW`.
        return (Xint::Invalid, value, j);
    }
    (Xint::Ok, value, j)
}

/// Why `-i`'s argument was refused, and with which errno: shuf.c:440 passes
/// `EOVERFLOW` for `LONGINT_OVERFLOW` and 0 otherwise.
#[derive(Clone, Copy, Debug, PartialEq)]
enum RangeErr {
    Invalid,
    Overflow,
}

/// glibc's `strerror (EOVERFLOW)`, the only errno text an option value can name here.
const EOVERFLOW_TEXT: &str = "Value too large for defined data type";

/// `shuf.c`'s `case 'i':` (shuf.c:409-443) for one argument: the range, or why it is
/// refused.
///
/// The `n_lines` arithmetic of shuf.c:436-443 is part of the answer, in wrapping
/// `size_t`: `LO = HI + 1` is GNU's empty input (accepted: measured `shuf -i 5-4`,
/// exit 0, no output), while a range whose count wraps to zero — `-i
/// 0-18446744073709551615` — is refused, because the test is
/// `(lo_input <= hi_input) == (n_lines == 0)`.
fn parse_range(raw: &[u8]) -> Result<(u64, u64), RangeErr> {
    // shuf.c:415 `xstrtoumax (optarg, &lo_end, 10, &u, nullptr)`
    let (e1, lo, at) = xstrtoumax(raw, true);
    if e1 == Xint::Overflow {
        return Err(RangeErr::Overflow);
    }
    if e1 != Xint::Ok {
        return Err(RangeErr::Invalid);
    }
    // shuf.c:418 `*lo_end != '-'`
    if at >= raw.len() || raw[at] != b'-' {
        return Err(RangeErr::Invalid);
    }
    // shuf.c:424 `xstrtoumax (lo_end + 1, nullptr, 10, &u, "")`
    let (e2, hi, _) = xstrtoumax(&raw[(at + 1)..], false);
    if e2 == Xint::Overflow {
        return Err(RangeErr::Overflow);
    }
    if e2 != Xint::Ok {
        return Err(RangeErr::Invalid);
    }
    let count = hi.wrapping_sub(lo).wrapping_add(1);
    if (lo <= hi) == (count == 0) {
        return Err(RangeErr::Invalid);
    }
    Ok((lo, hi))
}

/// GNU's whole line for a refused range: shuf.c:440-441
/// `error (EXIT_FAILURE, EOVERFLOW?, "%s: %s", _("invalid input range"), quote (optarg))`.
/// This is the text after `shuf: `; `quote` is the `Locale` style — the reference's
/// container is in `C.UTF-8`, so the argument comes back ‘quoted’ (measured).
fn refused_range(arg: &[u8], e: RangeErr) -> String {
    let mut m = "invalid input range: ".to_string();
    m += &quote_name(os_from_bytes(arg).as_os_str(), QuoteStyle::Locale);
    if e == RangeErr::Overflow {
        m += ": ";
        m += EOVERFLOW_TEXT;
    }
    m
}

/// Assigns one option's value, exactly where `shuf.c` does. `false` means the loop
/// stopped: `s.stopped` says how (`--help`/`--version` stop with no error).
fn apply(s: &mut Scan, o: Opt, value: &[u8]) -> bool {
    if o == Opt::Echo {
        s.echo = true;
        return true;
    }
    if o == Opt::Repeat {
        s.repeat = true;
        return true;
    }
    if o == Opt::Zero {
        s.zero = true;
        return true;
    }
    if o == Opt::Help {
        s.display = Some(Display::Help);
        return false;
    }
    if o == Opt::Version {
        s.display = Some(Display::Version);
        return false;
    }
    if o == Opt::Range {
        if s.input_range {
            // shuf.c:411-412: `multiple -i options specified`, then exit.
            s.stopped = Some(Stop::Refused("multiple -i options specified".to_string()));
            return false;
        }
        s.input_range = true;
        match parse_range(value) {
            Err(e) => {
                s.stopped = Some(Stop::Refused(refused_range(value, e)));
                return false;
            }
            Ok(r) => {
                s.range = Some(r);
                return true;
            }
        }
    }
    if o == Opt::Head {
        // shuf.c:445-456: OK → the minimum of what was given; OVERFLOW → ignored
        // entirely (measured: `-n 99999999999999999999 -e a b` prints both lines);
        // anything else → the reference's one line and exit.
        let (e, v, _) = xstrtoumax(value, false);
        if e == Xint::Overflow {
            return true;
        }
        if e != Xint::Ok {
            s.stopped = Some(Stop::Refused(format!(
                "invalid line count: {}",
                quote_name(os_from_bytes(value).as_os_str(), QuoteStyle::Locale),
            )));
            return false;
        }
        s.head_lines = s.head_lines.min(v);
        return true;
    }
    if o == Opt::Out {
        // shuf.c:458-461: a second, different `-o` is the reference's one line; the
        // same value twice is not an error (measured: `-o a -o a -e x` succeeds).
        let v = os_from_bytes(value);
        // shuf.c:458-461: a second, different `-o` is the reference's one line; the
        // same value twice is not an error (measured: `-o a -o a -e x` succeeds).
        if s.outfile.as_ref().is_some_and(|prev| *prev != v) {
            s.stopped = Some(Stop::Refused("multiple output files specified".to_string()));
            return false;
        }
        s.outfile = Some(v);
        return true;
    }
    // shuf.c:464-467: the same rule for `--random-source`.
    let v = os_from_bytes(value);
    if s.random_source.as_ref().is_some_and(|prev| *prev != v) {
        s.stopped = Some(Stop::Refused(
            "multiple random sources specified".to_string(),
        ));
        return false;
    }
    s.random_source = Some(v);
    true
}

/// An `OsString` whose encoded bytes are `b` (the platform helper of `src/platform/`, 04 §6).
fn os_from_bytes(b: &[u8]) -> OsString {
    crate::platform::os_from_bytes(b)
}

/// glibc's option loop over the same argv the core's model checked (04 §2). The shape is
/// `applets/head/src/args.rs::scan`: same table, same messages; only what each option
/// sets differs.
fn scan(args: &[OsString], table: &OptTable) -> Scan {
    let mut s = Scan {
        echo: false,
        input_range: false,
        range: None,
        head_lines: NO_HEAD_COUNT,
        outfile: None,
        random_source: None,
        repeat: false,
        zero: false,
        display: None,
        operands: Vec::new(),
        stopped: None,
    };
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        i += 1;
        let b = a.as_encoded_bytes();
        // glibc's wording quotes the argument as typed; option text is ASCII.
        let tok = String::from_utf8_lossy(b).into_owned(); // lint: allow(lossy) glibc messages
        if b == b"--" {
            s.operands.extend_from_slice(&args[i..]);
            return s;
        }
        if let Some(long) = b.strip_prefix(b"--") {
            let eq = long.iter().position(|c| *c == b'=');
            let (name, inline) = match eq {
                Some(p) => (&long[..p], Some(&long[(p + 1)..])),
                None => (long, None),
            };
            let key = String::from_utf8_lossy(name).into_owned(); // lint: allow(lossy) names are ASCII
            let (full, kind) = match table.lookup_long(&key) {
                LongMatch::Found(full, kind) => (full, kind),
                LongMatch::Ambiguous(c) => {
                    let list: Vec<String> = c.iter().map(|n| format!("'--{n}'")).collect();
                    s.stopped = Some(Stop::Usage(format!(
                        "option '{tok}' is ambiguous; possibilities: {}",
                        list.join(" "),
                    )));
                    return s;
                }
                LongMatch::None => {
                    s.stopped = Some(Stop::Usage(format!("unrecognized option '{tok}'")));
                    return s;
                }
            };
            let o = opt_of_long(full.to_string());
            match (kind, inline) {
                (ValueKind::None, Some(_)) => {
                    s.stopped = Some(Stop::Usage(format!(
                        "option '--{full}' doesn't allow an argument"
                    )));
                    return s;
                }
                (ValueKind::None, None) => {
                    if !apply(&mut s, o, b"") {
                        return s; // `--help`/`--version`: glibc prints and exits here
                    }
                }
                (ValueKind::Required, Some(v)) | (ValueKind::Optional, Some(v)) => {
                    if !apply(&mut s, o, v) {
                        return s;
                    }
                }
                (ValueKind::Required, None) | (ValueKind::Optional, None) => {
                    if i >= args.len() {
                        s.stopped = Some(Stop::Usage(format!(
                            "option '--{full}' requires an argument"
                        )));
                        return s;
                    }
                    let v = &args[i];
                    i += 1;
                    if !apply(&mut s, o, v.as_encoded_bytes()) {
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
            let o = match opt_of_short(c) {
                Some(o) => o,
                None => {
                    // The core's table rejects this before `parse()` is called (04 §2);
                    // the replay answers glibc's wording all the same.
                    s.stopped = Some(Stop::Usage(format!("invalid option -- '{c}'")));
                    return s;
                }
            };
            match table.short(c) {
                Some(ValueKind::None) => {
                    if !apply(&mut s, o, b"") {
                        return s;
                    }
                    k += 1;
                }
                Some(ValueKind::Required) | Some(ValueKind::Optional) => {
                    let value: &[u8] = if k + 1 < cluster.len() {
                        // `-n3`; `-n=3` is the value `=3`, exactly as glibc reads it
                        &cluster[(k + 1)..]
                    } else if i < args.len() {
                        let v = args[i].as_encoded_bytes();
                        i += 1;
                        v
                    } else {
                        s.stopped =
                            Some(Stop::Usage(format!("option requires an argument -- '{c}'")));
                        return s;
                    };
                    if !apply(&mut s, o, value) {
                        return s;
                    }
                    break;
                }
                None => {
                    s.stopped = Some(Stop::Usage(format!("invalid option -- '{c}'")));
                    return s;
                }
            }
        }
    }
    s
}

pub fn parse(m: &clap::ArgMatches, c: &ParseCtx) -> Result<ShufArgs, UsageError> {
    // The values come from the replay, not from clap (see the note at the top of the file).
    let _ = m;
    let table = OptTable::new(&command());
    let s = scan(&c.args, &table);
    if let Some(stop) = &s.stopped {
        return match stop {
            Stop::Usage(msg) => Err(UsageError::new(msg)),
            // The reference refused a value *inside* its option loop, and the core's
            // getopt error is at an argument after these (`options_cut`, api-0.80, 04
            // §2): glibc would have stopped at this option, so this message is the
            // whole answer — `UsageError::fatal` (no `Try` line, status 1).
            Stop::Refused(msg) if c.options_cut => Err(UsageError::fatal(msg, 1)),
            // With no getopt error after these, the reference prints this when its loop
            // reaches it and exits before opening any input, random source or output.
            // Not a usage error: it is carried to `run`, which prints the record
            // (head's `HeadArgs.error` is the same shape).
            Stop::Refused(msg) => Ok(finish(&s, Some(msg.to_string()))),
        };
    }
    // What `shuf.c` checks after its loop (shuf.c:486-497) is skipped on a cut: the
    // core's own error comes first (04 §2).
    if !c.options_cut {
        // shuf.c:488-491: `error (0, 0, _("cannot combine -e and -i options"));
        // usage (EXIT_FAILURE);` — the message, then the Try line, status 1.
        if s.echo && s.input_range {
            return Err(UsageError::new("cannot combine -e and -i options"));
        }
        // shuf.c:493-497: `input_range ? 0 < n_operands : !echo && 1 < n_operands`,
        // quoting `operand[!input_range]`: with `-i` the first operand, otherwise the
        // second one. With `-e` every operand is an ARG, never an error.
        let extra = match (s.input_range, s.echo) {
            (true, _) => !s.operands.is_empty(),
            (false, true) => false,
            (false, false) => s.operands.len() > 1,
        };
        if extra {
            let at = match s.input_range {
                true => 0_usize,
                false => 1_usize,
            };
            return Err(UsageError::new(format!(
                "extra operand {}",
                quote_name(s.operands[at].as_os_str(), QuoteStyle::Locale),
            )));
        }
    }
    Ok(finish(&s, None))
}

/// The scan's values as the applet's arguments.
fn finish(s: &Scan, error: Option<String>) -> ShufArgs {
    ShufArgs {
        echo: s.echo,
        range: s.range,
        head_count: s.head_lines,
        outfile: s.outfile.clone(),
        random_source: s.random_source.clone(),
        repeat: s.repeat,
        zero: s.zero,
        operands: s.operands.clone(),
        display: s.display,
        error,
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// The reference's option scan, exercised the way the core runs it: the getopt model
    /// first, then clap, then `parse`.
    pub fn p(argv: &[&str]) -> ShufArgs {
        parsed(argv).expect("parses")
    }

    fn parsed(argv: &[&str]) -> Result<ShufArgs, String> {
        let c = command();
        let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
        OptTable::new(&c)
            .validate(&raw)
            .map_err(|m| m.to_string())?;
        match c.try_get_matches_from(std::iter::once("shuf").chain(argv.iter().copied())) {
            Ok(m) => {
                let ctx = ParseCtx {
                    prog: "shuf".into(),
                    args: raw,
                    ..Default::default()
                };
                parse(&m, &ctx).map_err(|e| e.message)
            }
            Err(e) => Err(e.to_string()),
        }
    }
}
