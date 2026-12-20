// Derived from GNU coreutils 9.4 src/numfmt.c, Copyright (C) Free Software
// Foundation, Inc., GPL-3.0-or-later.
//! The option model: `command()` is the clap declaration the core builds its getopt
//! model from; `parse()` replays the arguments the way GNU's `getopt_long` loop in
//! `numfmt.c:1449` does, so every option value is validated *in argv order* and the
//! first error wins (spec card §2, pitfall 13).
//!
//! The replay follows `applets/head/src/args.rs`: clap's matches are not used (they
//! cannot produce the wording or the exit statuses); the core runs the same
//! [`OptTable`] model before `parse()` (with `OPTIONS_IN_ORDER`, so `ParseCtx::args`
//! stop at the failing option when `options_cut` is set), and this replay turns the
//! options into values, answering the same way.
//!
//! Errors GNU raises with `error (EXIT_FAILURE, 0, …)` — no `Try` line, exit 1 — are
//! [`UsageError::fatal`]; the `XARGMATCH` failures and the `set_fields` ones end in
//! `usage (EXIT_FAILURE)` and are plain [`UsageError::new`] (the core adds the
//! `Try 'numfmt --help'` line).

use gvnix_applet_api::getopt::{LongMatch, OptTable, ValueKind};
use gvnix_applet_api::prelude::*;
use std::ffi::OsString;

use crate::argmatch::xargmatch;
use crate::convert::{Padding, Scale, parse_format_string};
use crate::fields::set_fields;
use crate::unit::unit_to_umax;

pub mod options {
    pub const FROM: &str = "from";
    pub const FROM_UNIT: &str = "from-unit";
    pub const TO: &str = "to";
    pub const TO_UNIT: &str = "to-unit";
    pub const ROUND: &str = "round";
    pub const PADDING: &str = "padding";
    pub const SUFFIX: &str = "suffix";
    pub const GROUPING: &str = "grouping";
    pub const DELIMITER: &str = "delimiter";
    pub const FIELD: &str = "field";
    pub const DEBUG: &str = "debug";
    /// GNU's hidden `-debug` long option (token `---debug`): the same as `--debug` in a
    /// release build, which is what the reference image is.
    pub const DEV_DEBUG: &str = "-debug";
    pub const HEADER: &str = "header";
    pub const FORMAT: &str = "format";
    pub const INVALID: &str = "invalid";
    pub const ZERO_TERMINATED: &str = "zero-terminated";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

/// GNU's candidate lists, in `longopts` order (numfmt.c:72-124).
const SCALE_FROM_ARGS: &[&str] = &["none", "auto", "si", "iec", "iec-i"];
const SCALE_TO_ARGS: &[&str] = &["none", "si", "iec", "iec-i"];
const ROUND_ARGS: &[&str] = &["up", "down", "from-zero", "towards-zero", "nearest"];
const INVAL_ARGS: &[&str] = &["abort", "fail", "warn", "ignore"];

/// `enum inval_type` (numfmt.c:113).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Inval {
    #[default]
    Abort,
    Fail,
    Warn,
    Ignore,
}

/// `--help`/`--version`: glibc prints from inside the option loop and exits, so it wins
/// over anything after it and loses only to an error before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// The parsed invocation.
#[derive(Clone, Debug)]
pub struct NumfmtArgs {
    pub operands: Vec<OsString>,
    pub scale_from: Scale,
    pub scale_to: Scale,
    pub round: crate::convert::Round,
    pub inval: Inval,
    pub from_unit: u64,
    pub to_unit: u64,
    /// The `--padding` width, absolute value.
    pub padding_width: usize,
    pub padding_left: bool,
    /// `--suffix`: appended to output, trimmed from input.
    pub suffix: Option<Vec<u8>>,
    /// `--grouping` (a format `%'f` is folded in by `parse`).
    pub grouping: bool,
    /// `-d`: `None` is the default (blanks separate fields).
    pub delimiter: Option<u8>,
    /// `--field`: `None` is "field 1 only".
    pub fields: Option<Vec<(u64, u64)>>,
    pub debug: bool,
    /// `--header[=N]`: `0` means not given.
    pub header: u64,
    /// `--format`, already parsed.
    pub format: Option<crate::convert::FormatSpec>,
    /// The whole `--format` string (kept for `--debug`'s override warning order).
    pub format_str: Option<Vec<u8>>,
    pub zero: bool,
    pub display: Option<Display>,
    /// The `--debug` warnings GNU prints after its option loop, in order (numfmt.c:1615+).
    pub warnings: Vec<String>,
    /// `--debug` "--format padding overriding --padding" (raised during the format parse).
    pub padding_override_warning: bool,
}

fn value_arg(id: &'static str, long: &'static str, help: &'static str) -> clap::Arg {
    clap::Arg::new(id)
        .long(long)
        .value_name("VAL")
        .action(ArgAction::Set)
        .num_args(1)
        // glibc's getopt_long takes the next argv as the value even when it
        // starts with `-` (`--padding -8`, `--field -,3`, `--format --%f--`).
        .allow_hyphen_values(true)
        .value_parser(value_parser!(OsString))
        .help(help)
}

fn flag_arg(id: &'static str, long: &'static str, help: &'static str) -> clap::Arg {
    clap::Arg::new(id)
        .long(long)
        .action(ArgAction::SetTrue)
        .help(help)
}

pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("numfmt")
        .about("Convert numbers to human-readable form.")
        .override_usage("numfmt [OPTION]... [NUMBER]...")
        // GNU's layout: usage, summary, options.
        .help_template("{usage-heading} {usage}\n\n{about-with-newline}\n{options}\n{after-help}")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .args_override_self(true)
        .infer_long_args(true)
        .arg(value_arg(
            FROM,
            FROM,
            "parse numbers using given unit [none|auto|si|iec|iec-i]",
        ))
        .arg(value_arg(
            FROM_UNIT,
            FROM_UNIT,
            "scale input by given unit [N|suffix]",
        ))
        .arg(value_arg(
            TO,
            TO,
            "convert to human-readable form using given unit",
        ))
        .arg(value_arg(
            TO_UNIT,
            TO_UNIT,
            "scale output by given unit [N|suffix]",
        ))
        .arg(value_arg(
            ROUND,
            ROUND,
            "rounding method [up|down|from-zero|towards-zero|nearest]",
        ))
        .arg(value_arg(
            PADDING,
            PADDING,
            "right-pad numbers to given width",
        ))
        .arg(value_arg(SUFFIX, SUFFIX, "add SUFFIX to output numbers"))
        .arg(flag_arg(
            GROUPING,
            GROUPING,
            "use locale-based group formatting (e.g. 1'000'000)",
        ))
        .arg(
            clap::Arg::new(DELIMITER)
                .short('d')
                .long(DELIMITER)
                .value_name("DELIM")
                .action(ArgAction::Set)
                .num_args(1)
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString))
                .help("use DELIM as field delimiter instead of whitespace"),
        )
        .arg(value_arg(
            FIELD,
            FIELD,
            "convert only given comma-separated FIELDS",
        ))
        .arg(flag_arg(DEBUG, DEBUG, "print debug information").alias(DEV_DEBUG))
        .arg(
            clap::Arg::new(HEADER)
                .long(HEADER)
                .value_name("N")
                .action(ArgAction::Set)
                .num_args(0..=1)
                // glibc's `optional_argument`: the value is only `--header=N`, never the
                // next argument.
                .require_equals(true)
                .value_parser(value_parser!(OsString))
                .help("skip N header lines [1]"),
        )
        .arg(value_arg(FORMAT, FORMAT, "format string for output"))
        .arg(value_arg(
            INVALID,
            INVALID,
            "invalid number handling [abort|fail|warn|ignore]",
        ))
        .arg(
            flag_arg(
                ZERO_TERMINATED,
                ZERO_TERMINATED,
                "line delimiter is NUL, not newline",
            )
            .short('z'), // GNU: {"zero-terminated", no_argument, nullptr, 'z'}
        )
        .arg(
            clap::Arg::new(HELP)
                .long(HELP)
                .action(ArgAction::SetTrue)
                .help("display this help and exit"),
        )
        .arg(
            clap::Arg::new(VERSION)
                .long(VERSION)
                .action(ArgAction::SetTrue)
                .help("output version information and exit"),
        )
        .arg(
            clap::Arg::new("operands")
                .num_args(0..)
                .value_parser(value_parser!(OsString)),
        )
        .after_help(
            "Numbers may be given as arguments, one per line; with no arguments each input\n\
             line is a number with optional fields.\n\n\
             Suffixes: K M G T P E Z Y R Q (powers of 1000), or 1024-based with Ki Mi Gi.\n",
        )
}

/// The `--help` text: GNU's own, byte for byte (recorded from the reference image).
pub fn help_text() -> &'static str {
    include_str!("help/numfmt.txt")
}

/// The text of `numfmt --version` (stdout, exit 0): gvnix's, as every applet's (08 §2;
/// G12 round 1 finding 3: it printed GNU's text, naming GNU's author and the FSF).
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Numfmt as gvnix_applet_api::AppletImpl>::META)
}

/// What stopped the replay.
enum Stop {
    /// A getopt error: `<prog>: <message>`, `Try` line, exit 1.
    Usage(String),
    /// An `error (EXIT_FAILURE, 0, …)` in the loop: message only, exit 1.
    Fatal(String),
}

struct Scan {
    scale_from: Scale,
    scale_to: Scale,
    round: crate::convert::Round,
    inval: Inval,
    from_unit: u64,
    to_unit: u64,
    padding_width: usize,
    padding_left: bool,
    suffix: Option<Vec<u8>>,
    grouping: bool,
    delimiter: Option<u8>,
    fields: Option<Vec<(u64, u64)>>,
    debug: bool,
    header: u64,
    format_str: Option<Vec<u8>>,
    zero: bool,
    display: Option<Display>,
    operands: Vec<OsString>,
    stopped: Option<Stop>,
}

impl Default for Scan {
    fn default() -> Scan {
        Scan {
            scale_from: Scale::None,
            scale_to: Scale::None,
            round: crate::convert::Round::default(),
            inval: Inval::default(),
            from_unit: 1,
            to_unit: 1,
            padding_width: 0,
            padding_left: false,
            suffix: None,
            grouping: false,
            delimiter: None,
            fields: None,
            debug: false,
            header: 0,
            format_str: None,
            zero: false,
            display: None,
            operands: Vec::new(),
            stopped: None,
        }
    }
}

/// glibc's `getopt_long` over `args` (already minus `argv[0]`), validating each option
/// value where the loop meets it.
fn scan(args: &[OsString], table: &OptTable) -> Scan {
    let mut s = Scan::default();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        i += 1;
        let b = a.as_encoded_bytes();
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
            match (full.as_str(), kind, inline) {
                (_, ValueKind::None, Some(_)) => {
                    s.stopped = Some(Stop::Usage(format!(
                        "option '--{full}' doesn't allow an argument"
                    )));
                    return s;
                }
                (_, ValueKind::None, None) => {
                    if !apply_flag(&mut s, &full) {
                        return s;
                    }
                }
                // glibc's `optional_argument`: the value is only ever `--header=N`.
                (options::HEADER, ValueKind::Optional, Some(v)) => {
                    if !apply_header(&mut s, v) {
                        return s;
                    }
                }
                (options::HEADER, ValueKind::Optional, None) => {
                    s.header = 1;
                }
                (_, _, Some(v)) => {
                    if !apply_value(&mut s, &full, v) {
                        return s;
                    }
                }
                (_, ValueKind::Required, None) => {
                    if i >= args.len() {
                        s.stopped = Some(Stop::Usage(format!(
                            "option '--{full}' requires an argument"
                        )));
                        return s;
                    }
                    let v = args[i].as_encoded_bytes();
                    i += 1;
                    if !apply_value(&mut s, &full, v) {
                        return s;
                    }
                }
                (_, ValueKind::Optional, None) => {}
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
            match table.short(c) {
                None => {
                    s.stopped = Some(Stop::Usage(format!("invalid option -- '{c}'")));
                    return s;
                }
                Some(ValueKind::None) => {
                    if !apply_flag_short(&mut s, c) {
                        return s;
                    }
                    k += 1;
                }
                Some(ValueKind::Required) => {
                    // `-dX` and `-d=X`: glibc reads the value as the rest of the cluster,
                    // `=` included.
                    let value: &[u8] = if k + 1 < cluster.len() {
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
                    if !apply_value_short(&mut s, c, value) {
                        return s;
                    }
                    break;
                }
                Some(ValueKind::Optional) => {
                    // numfmt has no short optional option; the table cannot say this.
                    s.stopped = Some(Stop::Usage(format!("invalid option -- '{c}'")));
                    return s;
                }
            }
        }
    }
    s
}

/// A no-value long option reached by its long name; false ends the loop.
fn apply_flag(s: &mut Scan, long: &str) -> bool {
    use options::*;
    match long {
        GROUPING => s.grouping = true,
        // The hidden GNU form (token `---debug`) is the same in a release build.
        DEBUG | DEV_DEBUG => s.debug = true,
        ZERO_TERMINATED => s.zero = true,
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

fn apply_flag_short(s: &mut Scan, c: char) -> bool {
    if c == 'z' {
        s.zero = true;
    }
    true
}

/// A required-value option reached by its long name.
fn apply_value(s: &mut Scan, long: &str, value: &[u8]) -> bool {
    use options::*;
    match long {
        FROM => match xargmatch("--from", value, SCALE_FROM_ARGS) {
            Ok(0) => s.scale_from = Scale::None,
            Ok(1) => s.scale_from = Scale::Auto,
            Ok(2) => s.scale_from = Scale::Si,
            Ok(3) => s.scale_from = Scale::Iec,
            Ok(4) => s.scale_from = Scale::IecI,
            Err(m) => {
                s.stopped = Some(Stop::Usage(m));
                return false;
            }
            // `xargmatch` only answers with an index into the table just passed.
            Ok(_) => {}
        },
        FROM_UNIT => match unit_to_umax(value) {
            Ok(n) => s.from_unit = n,
            Err(m) => {
                s.stopped = Some(Stop::Fatal(m));
                return false;
            }
        },
        TO => match xargmatch("--to", value, SCALE_TO_ARGS) {
            Ok(0) => s.scale_to = Scale::None,
            Ok(1) => s.scale_to = Scale::Si,
            Ok(2) => s.scale_to = Scale::Iec,
            Ok(3) => s.scale_to = Scale::IecI,
            Err(m) => {
                s.stopped = Some(Stop::Usage(m));
                return false;
            }
            // `xargmatch` only answers with an index into the table just passed.
            Ok(_) => {}
        },
        TO_UNIT => match unit_to_umax(value) {
            Ok(n) => s.to_unit = n,
            Err(m) => {
                s.stopped = Some(Stop::Fatal(m));
                return false;
            }
        },
        ROUND => match xargmatch("--round", value, ROUND_ARGS) {
            Ok(0) => s.round = crate::convert::Round::Up,
            Ok(1) => s.round = crate::convert::Round::Down,
            Ok(2) => s.round = crate::convert::Round::FromZero,
            Ok(3) => s.round = crate::convert::Round::ToZero,
            Ok(4) => s.round = crate::convert::Round::Nearest,
            Err(m) => {
                s.stopped = Some(Stop::Usage(m));
                return false;
            }
            // `xargmatch` only answers with an index into the table just passed.
            Ok(_) => {}
        },
        PADDING => match parse_padding(value) {
            Some((width, left)) => {
                s.padding_width = width;
                s.padding_left = left;
            }
            None => {
                s.stopped = Some(Stop::Fatal(format!(
                    "invalid padding value {}",
                    crate::argmatch::quote_bytes(value)
                )));
                return false;
            }
        },
        SUFFIX => s.suffix = Some(value.to_vec()),
        FIELD => {
            if s.fields.is_some() {
                s.stopped = Some(Stop::Fatal("multiple field specifications".into()));
                return false;
            }
            match set_fields(value) {
                Ok(r) => s.fields = Some(r),
                Err(m) => {
                    s.stopped = Some(Stop::Usage(m));
                    return false;
                }
            }
        }
        HEADER => {
            if !apply_header(s, value) {
                return false;
            }
        }
        FORMAT => s.format_str = Some(value.to_vec()),
        DELIMITER => {
            // numfmt.c:1553, same rule as `-d`: empty means NUL, longer is refused.
            if !value.is_empty() && value.len() > 1 {
                s.stopped = Some(Stop::Fatal(
                    "the delimiter must be a single character".into(),
                ));
                return false;
            }
            s.delimiter = Some(value.first().copied().unwrap_or(0));
        }
        INVALID => match xargmatch("--invalid", value, INVAL_ARGS) {
            Ok(0) => s.inval = Inval::Abort,
            Ok(1) => s.inval = Inval::Fail,
            Ok(2) => s.inval = Inval::Warn,
            Ok(3) => s.inval = Inval::Ignore,
            Err(m) => {
                s.stopped = Some(Stop::Usage(m));
                return false;
            }
            // `xargmatch` only answers with an index into the table just passed.
            Ok(_) => {}
        },
        _ => {}
    }
    true
}

fn apply_value_short(s: &mut Scan, c: char, value: &[u8]) -> bool {
    match c {
        'd' => {
            // numfmt.c:1553: `-d ''` means the NUL byte is the delimiter; anything
            // longer is refused.
            if !value.is_empty() && value.len() > 1 {
                s.stopped = Some(Stop::Fatal(
                    "the delimiter must be a single character".into(),
                ));
                return false;
            }
            s.delimiter = Some(value.first().copied().unwrap_or(0));
            true
        }
        _ => apply_flag_short(s, c),
    }
}

/// `--header[=N]` (numfmt.c:1583): `xstrtoumax` base 10, no suffix, and `0` is refused.
fn apply_header(s: &mut Scan, value: &[u8]) -> bool {
    match parse_xstrtoumax(value) {
        Some(0) | None => {
            s.stopped = Some(Stop::Fatal(format!(
                "invalid header value {}",
                crate::argmatch::quote_bytes(value)
            )));
            false
        }
        Some(n) => {
            s.header = n;
            true
        }
    }
}

/// `xstrtol (optarg, nullptr, 10, &padding_width, "")` plus the two guards
/// (numfmt.c:1512): a plain base-10 `strtol` value, not `0`, not below `-LONG_MAX`.
fn parse_padding(value: &[u8]) -> Option<(usize, bool)> {
    let text = std::str::from_utf8(value).ok()?;
    let mut chars = text.chars();
    // strtol skips leading blanks and one sign.
    let mut neg = false;
    let mut first_digit = None;
    loop {
        match chars.next() {
            Some(' ') | Some('\t') => {}
            Some('+') => {}
            Some('-') => {
                neg = true;
                break;
            }
            Some(c) if c.is_ascii_digit() => {
                first_digit = Some(c);
                break;
            }
            _ => return None,
        }
    }
    let digits_at = first_digit.into_iter().chain(chars);
    let mut v: i128 = 0;
    let mut digits = 0;
    for c in digits_at {
        if !c.is_ascii_digit() {
            return None;
        }
        digits += 1;
        if digits <= 19 && v <= i128::from(i64::MAX) {
            v = v * 10 + i128::from(c as u8 - b'0');
        } else {
            return None; // past LONG_MAX: out
        }
    }
    if neg {
        v = -v;
    }
    if v == 0 || v > i128::from(i64::MAX) || v < -(i128::from(i64::MAX)) {
        return None;
    }
    let left = v < 0;
    Some((v.unsigned_abs() as usize, left))
}

/// gnulib's `xstrtoumax (optarg, nullptr, 10, &header, "")`: optional blanks and one
/// `+`, digits only, all of it consumed.
fn parse_xstrtoumax(value: &[u8]) -> Option<u64> {
    let mut i = 0;
    while matches!(value.get(i), Some(b' ') | Some(b'\t')) {
        i += 1;
    }
    if *value.get(i).unwrap_or(&0) == b'+' {
        i += 1;
    }
    let mut v: u128 = 0;
    let mut digits = 0;
    while let Some(&d) = value.get(i) {
        if !d.is_ascii_digit() {
            break;
        }
        digits += 1;
        if digits <= 20 && v <= u128::from(u64::MAX) {
            v = v * 10 + u128::from(d - b'0');
            if v > u128::from(u64::MAX) {
                return None;
            }
        } else {
            return None;
        }
        i += 1;
    }
    if digits == 0 || i != value.len() {
        return None;
    }
    Some(v as u64)
}

pub fn parse(m: &ArgMatches, c: &ParseCtx) -> Result<NumfmtArgs, UsageError> {
    // The values come from the replay below, not from clap (see the note above).
    let _ = m;
    parse_replay(&c.args, c.options_cut)
}

/// The replay on its own: what [`parse`] does, for tests that the core's getopt model
/// would have rejected before clap (a bad short option never reaches `parse`).
pub fn parse_replay(args: &[OsString], options_cut: bool) -> Result<NumfmtArgs, UsageError> {
    let table = OptTable::new(&command());
    let s = scan(args, &table);
    if let Some(stop) = s.stopped {
        return match stop {
            Stop::Usage(msg) => Err(UsageError::new(msg)),
            Stop::Fatal(msg) => Err(UsageError::fatal(msg, 1)),
        };
    }
    // Everything after the option loop (numfmt.c:1615-1638). With `options_cut` the
    // core's getopt error at the next argument comes first, so none of it is checked.
    let mut warnings: Vec<String> = Vec::new();
    let mut format: Option<crate::convert::FormatSpec> = None;
    let mut padding_override_warning = false;
    let mut grouping = s.grouping;
    let mut pad = Padding {
        width: s.padding_width,
        left: s.padding_left,
    };
    if !options_cut {
        // format && --grouping: exit 1, no Try line.
        if s.format_str.is_some() && s.grouping {
            return Err(UsageError::fatal(
                "--grouping cannot be combined with --format",
                1,
            ));
        }
        // The no-op warning (numfmt.c:1621): before the format is parsed, and keyed on
        // the raw options, not on what they become.
        if s.debug
            && s.scale_from == Scale::None
            && s.scale_to == Scale::None
            && !s.grouping
            && s.padding_width == 0
            && s.format_str.is_none()
        {
            warnings.push("no conversion option specified".into());
        }
        if let Some(fmt) = &s.format_str {
            let (spec, warn) = match parse_format_string(fmt, &mut pad, s.padding_width != 0) {
                Ok(v) => v,
                Err(m) => {
                    let mut e = UsageError::fatal(m, 1);
                    e.earlier = warnings;
                    return Err(e);
                }
            };
            padding_override_warning = warn;
            if spec.grouping {
                grouping = true;
            }
            format = Some(spec);
        }
        if grouping {
            if s.scale_to != Scale::None {
                let mut e = UsageError::fatal("grouping cannot be combined with --to", 1);
                e.earlier = warnings;
                return Err(e);
            }
            // The C locale (`C`/`POSIX`/`C.UTF-8`) groups nothing (spec card §3).
            if s.debug {
                warnings.push("grouping has no effect in this locale".into());
            }
        }
    }
    if s.debug && !s.operands.is_empty() && s.header != 0 {
        warnings.push("--header ignored with command-line input".into());
    }
    if padding_override_warning && s.debug {
        // numfmt.c:1103: printed while the format is parsed, so before the other
        // post-loop warnings that follow it there.
        warnings.insert(0, "--format padding overriding --padding".into());
    }
    Ok(NumfmtArgs {
        operands: s.operands,
        scale_from: s.scale_from,
        scale_to: s.scale_to,
        round: s.round,
        inval: s.inval,
        from_unit: s.from_unit,
        to_unit: s.to_unit,
        padding_width: pad.width,
        padding_left: pad.left,
        suffix: s.suffix,
        grouping,
        delimiter: s.delimiter,
        fields: s.fields,
        debug: s.debug,
        header: s.header,
        format,
        format_str: s.format_str,
        zero: s.zero,
        display: s.display,
        warnings,
        padding_override_warning,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_args(args: &[&str]) -> Result<NumfmtArgs, UsageError> {
        let argv: Vec<OsString> = args.iter().map(OsString::from).collect();
        parse_replay(&argv, false)
    }

    #[test]
    fn no_args_is_a_noop() {
        let a = parse_args(&[]).unwrap();
        assert_eq!(a.scale_from, Scale::None);
        assert_eq!(a.scale_to, Scale::None);
        assert!(a.warnings.is_empty());
    }

    #[test]
    fn help_is_gnus_and_version_is_gvnixs() {
        // --help: GNU coreutils 9.4's text (spec card §2); --version: gvnix's
        // (08 §2, G12 round 1 finding 3: it printed GNU's authors and the FSF's
        // copyright).
        assert!(help_text().starts_with("Usage: numfmt"));
        assert!(help_text().contains("--to=UNIT"));
        assert!(version_text().starts_with("numfmt (gvnix, GNU coreutils compatible) 9.4\n"));
        assert!(version_text().contains("Copyright (C) 2026 gvnix authors."));
        assert!(version_text().contains("License GPLv3+"));
        assert!(version_text().contains("Tested against GNU coreutils 9.4"));
        assert!(!version_text().contains("GNU coreutils)"));
        assert!(!version_text().contains("Free Software Foundation"));
        assert!(!version_text().contains("Written by"));
    }

    #[test]
    fn to_si_and_round() {
        let a = parse_args(&["--to=si", "--round=up", "1500"]).unwrap();
        assert_eq!(a.scale_to, Scale::Si);
        assert_eq!(a.round, crate::convert::Round::Up);
        assert_eq!(a.operands.len(), 1);
    }

    #[test]
    fn xargmatch_errors_carry_the_candidate_list() {
        let e = parse_args(&["--to=auto"]).unwrap_err();
        assert!(
            e.message.contains("invalid argument ‘auto’ for ‘--to’"),
            "{}",
            e.message
        );
        assert!(e.message.contains("Valid arguments are:"), "{}", e.message);
        assert!(e.hint);
    }

    #[test]
    fn padding_guards() {
        assert!(parse_args(&["--padding=0"]).is_err());
        assert!(parse_args(&["--padding=x"]).is_err());
        // Past LONG_MAX: glibc's strtol sets ERANGE.
        assert!(parse_args(&["--padding=9223372036854775808"]).is_err());
        let a = parse_args(&["--padding=-10"]).unwrap();
        assert_eq!(a.padding_width, 10);
        assert!(a.padding_left);
    }

    #[test]
    fn delimiter_rules() {
        let a = parse_args(&["-d:"]).unwrap();
        assert_eq!(a.delimiter, Some(b':'));
        // `-d` alone: glibc wants an argument (`option requires an argument -- 'd'`);
        // `-d ''` is the NUL delimiter (numfmt.c:1553).
        let e = parse_args(&["-d"]).unwrap_err();
        assert!(
            e.message.contains("option requires an argument -- 'd'"),
            "{}",
            e.message
        );
        let a = parse_args(&["-d", ""]).unwrap();
        assert_eq!(a.delimiter, Some(0));
        assert!(parse_args(&["-d", "ab"]).is_err());
        let e = parse_args(&["-d", "ab"]).unwrap_err();
        assert!(!e.hint);
    }

    #[test]
    fn header_forms() {
        let a = parse_args(&["--header"]).unwrap();
        assert_eq!(a.header, 1);
        let a = parse_args(&["--header=3"]).unwrap();
        assert_eq!(a.header, 3);
        // glibc's optional_argument: `--header 3` leaves 3 as an operand.
        let a = parse_args(&["--header", "3"]).unwrap();
        assert_eq!(a.header, 1);
        assert_eq!(a.operands.len(), 1);
        assert!(parse_args(&["--header=0"]).is_err());
        assert!(parse_args(&["--header=x"]).is_err());
    }

    #[test]
    fn format_and_grouping_conflicts() {
        let e = parse_args(&["--grouping", "--format=%f"]).unwrap_err();
        assert_eq!(e.message, "--grouping cannot be combined with --format");
        let e = parse_args(&["--grouping", "--to=si"]).unwrap_err();
        assert_eq!(e.message, "grouping cannot be combined with --to");
        let a = parse_args(&["--format=%'f"]).unwrap();
        assert!(a.grouping);
        assert!(a.format.as_ref().unwrap().grouping);
    }

    #[test]
    fn debug_warnings() {
        let a = parse_args(&["--debug"]).unwrap();
        assert_eq!(a.warnings, vec!["no conversion option specified"]);
        let a = parse_args(&["--debug", "--suffix=X", "1000"]).unwrap();
        assert_eq!(a.warnings, vec!["no conversion option specified"]);
        let a = parse_args(&["--debug", "--to=si", "1"]).unwrap();
        assert!(a.warnings.is_empty());
        let a = parse_args(&["--debug", "--header", "1000"]).unwrap();
        assert!(
            a.warnings
                .contains(&"--header ignored with command-line input".to_string())
        );
    }

    #[test]
    fn negative_numbers_are_options() {
        // `-5`: getopt's "invalid option" (pitfall 4).
        let e = parse_args(&["-5"]).unwrap_err();
        assert!(e.message.contains("invalid option -- '5'"), "{}", e.message);
        // After `--`, an operand.
        let a = parse_args(&["--", "-5"]).unwrap();
        assert_eq!(a.operands.len(), 1);
    }

    #[test]
    fn fields_replay() {
        let a = parse_args(&["--field=1,3"]).unwrap();
        assert_eq!(a.fields, Some(vec![(1, 1), (3, 3)]));
        let e = parse_args(&["--field=0"]).unwrap_err();
        assert!(
            e.message.contains("fields are numbered from 1"),
            "{}",
            e.message
        );
        let e = parse_args(&["--field=2-1"]).unwrap_err();
        assert!(
            e.message.contains("invalid decreasing range"),
            "{}",
            e.message
        );
        // The second `--field` is refused.
        let e = parse_args(&["--field=1", "--field=2"]).unwrap_err();
        assert!(!e.hint);
        assert_eq!(e.message, "multiple field specifications");
    }

    #[test]
    fn unit_sizes() {
        let a = parse_args(&["--from-unit=K", "--to-unit=1024"]).unwrap();
        assert_eq!(a.from_unit, 1000);
        assert_eq!(a.to_unit, 1024);
        let e = parse_args(&["--from-unit=0"]).unwrap_err();
        assert!(!e.hint);
        assert!(e.message.starts_with("invalid unit size:"));
        let a = parse_args(&["--from-unit=Ki"]).unwrap();
        assert_eq!(a.from_unit, 1024);
    }

    #[test]
    fn option_order_first_error_wins() {
        // `--padding=0` is refused where it is met, before a later bad option.
        let e = parse_args(&["--padding=0", "--to=auto"]).unwrap_err();
        assert!(e.message.starts_with("invalid padding value"));
        // An unrecognized option stops the loop; nothing after it is validated.
        let e = parse_args(&["--to=auto", "--nope"]).unwrap_err();
        assert!(e.message.contains("--to"));
    }
}
