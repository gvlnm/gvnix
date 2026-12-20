//! `csplit`'s arguments: GNU's option loop replayed over the raw argv, exactly as
//! `applets/split` does it (04 §2). The messages, their order and the exit statuses are
//! `csplit.c`'s, not clap's: clap only declares the shape of the command, and `parse`
//! replays the reference's loop (`csplit.c:1296-1400`) over `ParseCtx::args`.
//!
//! The `-b` format is validated here, where the reference validates it (`max_out`,
//! `csplit.c:1230-1294`, called from `main` before the input is opened), and the same
//! struct renders each output file name (`make_filename`, `csplit.c:926-941`).

use gvnix_applet_api::getopt::{LongMatch, OptTable, ValueKind};
use gvnix_applet_api::prelude::*;
use std::ffi::OsString;

pub mod options {
    pub const PREFIX: &str = "prefix";
    pub const SUFFIX_FORMAT: &str = "suffix-format";
    pub const KEEP_FILES: &str = "keep-files";
    pub const DIGITS: &str = "digits";
    pub const QUIET: &str = "quiet";
    pub const SILENT: &str = "silent";
    pub const SUPPRESS_MATCHED: &str = "suppress-matched";
    pub const ELIDE_EMPTY_FILES: &str = "elide-empty-files";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
    pub const OPERANDS: &str = "operands";
}

/// `--help`/`--version`: glibc prints from inside the option loop and exits, so nothing
/// after them is looked at (measured: `csplit --help -Q` prints the help, `csplit -Q --help`
/// reports the invalid option).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// The default number of digits in the output names (`csplit.c:58`: `#define DEFAULT_DIGITS 2`).
pub const DEFAULT_DIGITS: u64 = 2;

/// `INT_STRLEN_BOUND(int)` (`csplit.c:60`): the longest a decimal `int` can be, the width
/// the default name is sized for when no `-b` is given.
const INT_STRLEN_BOUND: u64 = (std::mem::size_of::<i32>() as u64 * 8).div_ceil(3) + 1;

/// The largest `-n` value the reference accepts: `xdectoimax (optarg, 0, MIN (INT_MAX,
/// IDX_MAX), …)` (`csplit.c:1330-1331`).
const DIGITS_MAX: u64 = i32::MAX as u64;

/// A `-b/--suffix-format` value that passed `max_out`'s checks, kept as the reference keeps
/// it: the bytes handed to `sprintf` for every output name (`make_filename`,
/// `csplit.c:926-941`).
#[derive(Clone, Debug)]
pub struct SuffixFormat {
    raw: Vec<u8>,
}

/// `get_format_flags` (`csplit.c:1187-1218`): the printf flags the reference reads.
const FLAG_THOUSANDS: u8 = 1; // `'`
const FLAG_ALTERNATIVE: u8 = 2; // `#`

/// A GNU C `isdigit`.
fn is_digit(c: u8) -> bool {
    c.is_ascii_digit()
}

/// `check_format_conv_type` (`csplit.c:1220-1277`) applied to the conversion character at
/// `raw[i]` (a NUL past the end, as the reference's `f` points at it). Returns the flags
/// the conversion is compatible with, or the reference's error message.
fn check_format_conv_type(raw: &[u8], i: usize, flags: u8) -> Result<(), String> {
    let ch = *raw.get(i).unwrap_or(&0);
    let compatible = match ch {
        b'd' | b'i' => FLAG_THOUSANDS,
        b'u' => FLAG_THOUSANDS,
        b'o' | b'x' | b'X' => FLAG_ALTERNATIVE,
        0 => return Err("missing conversion specifier in suffix".to_string()),
        _ => {
            // `isprint (ch)` in the running locale: printable ASCII, and nothing else —
            // the C.UTF-8 locale the tests run in prints no byte above 0x7f.
            if (0x20..=0x7e).contains(&ch) {
                return Err(format!(
                    "invalid conversion specifier in suffix: {}",
                    ch as char
                ));
            }
            return Err(format!(
                "invalid conversion specifier in suffix: \\{:.3o}",
                ch
            ));
        }
    };
    if flags & !compatible != 0 {
        // The reported flag: the alternative one when it is set, else the thousands one
        // (`csplit.c:1262-1271`).
        let fc = if flags & !compatible & FLAG_ALTERNATIVE != 0 {
            b'#'
        } else {
            b'\''
        };
        return Err(format!(
            "invalid flags in conversion specification: %{}{}",
            fc as char, ch as char
        ));
    }
    Ok(())
}

/// `max_out` (`csplit.c:1230-1294`): validate the format, and return the length the widest
/// name renders to (the reference uses it to size the name buffer; here it decides which
/// values answer `memory exhausted`, `NOTES.md` §"Suffix sizes").
pub fn validate_format(raw: &[u8]) -> Result<(SuffixFormat, u64), String> {
    let mut percent = false;
    // An upper bound on the widest rendered name suffix: the literal bytes, plus for each
    // conversion the width or the value's length, whichever is wider, plus room for an
    // alternative-form prefix. The reference computes `snprintf (NULL, 0, format, INT_MAX)`
    // exactly; the bound decides only which values answer `memory exhausted` (`NOTES.md`
    // §"Suffix sizes"), where a few bytes over- or under-counting change nothing.
    let mut max: u64 = 0;
    let mut literal: u64 = 0;
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'%' {
            max += literal;
            literal = 0;
            i += 1; // `*++f`
            if i < raw.len() && raw[i] == b'%' {
                // `%%`: a literal percent, not a conversion (`csplit.c:1233-1234`).
                literal += 1;
                i += 1;
                continue;
            }
            if percent {
                return Err("too many % conversion specifications in suffix".to_string());
            }
            percent = true;
            // `get_format_flags` (`csplit.c:1187-1218`).
            let mut flags = 0u8;
            loop {
                match raw.get(i) {
                    Some(b'-') | Some(b'0') => i += 1,
                    Some(b'\'') => {
                        flags |= FLAG_THOUSANDS;
                        i += 1;
                    }
                    Some(b'#') => {
                        flags |= FLAG_ALTERNATIVE;
                        i += 1;
                    }
                    _ => break,
                }
            }
            // the width (`csplit.c:1237-1238`).
            let mut width: u64 = 0;
            while raw.get(i).copied().is_some_and(is_digit) {
                width = width
                    .saturating_mul(10)
                    .saturating_add(u64::from(raw[i] - b'0'));
                i += 1;
            }
            // the precision (`csplit.c:1239-1241`).
            let mut prec: u64 = 0;
            if raw.get(i) == Some(&b'.') {
                i += 1;
                while raw.get(i).copied().is_some_and(is_digit) {
                    prec = prec
                        .saturating_mul(10)
                        .saturating_add(u64::from(raw[i] - b'0'));
                    i += 1;
                }
            }
            check_format_conv_type(raw, i, flags)?;
            i += 1; // past the conversion character
            // The widest this conversion renders: the width when it is wider than the
            // value (11 is `INT_MAX` in decimal, more than any base renders), the
            // precision when it is wider than that, and 2 for an alternative-form prefix.
            let value_len = 11u64.max(prec);
            max += width.max(value_len) + 2;
        } else {
            literal += 1;
            i += 1;
        }
    }
    max += literal;
    if !percent {
        return Err("missing % conversion specification in suffix".to_string());
    }
    Ok((SuffixFormat { raw: raw.to_vec() }, max))
}

impl SuffixFormat {
    /// The format's bytes as given on the command line.
    pub fn bytes(&self) -> &[u8] {
        &self.raw
    }

    /// The name suffix for `num`: the format with its one conversion filled in, exactly as
    /// `make_filename`'s `sprintf (suffix, format, num)` renders it (`csplit.c:933-934`).
    ///
    /// The C locale is the one the tests and the reference image run in: `'` (the thousands
    /// grouping) is then a no-op — measured on GNU 9.4: `-b "%'d"` with 1001 pieces names
    /// them `xx0`…`xx1000`, not `xx1'000`.
    pub fn render(&self, num: u64) -> Vec<u8> {
        let mut out = Vec::new();
        let raw = &self.raw;
        let mut i = 0;
        while i < raw.len() {
            if raw[i] == b'%' && i + 1 < raw.len() && raw[i + 1] == b'%' {
                out.push(b'%');
                i += 2;
                continue;
            }
            if raw[i] != b'%' {
                out.push(raw[i]);
                i += 1;
                continue;
            }
            i += 1;
            // flags
            let mut left = false;
            let mut zero = false;
            let mut alt = false;
            loop {
                match raw.get(i) {
                    Some(b'-') => {
                        left = true;
                        i += 1;
                    }
                    Some(b'0') => {
                        zero = true;
                        i += 1;
                    }
                    Some(b'\'') => i += 1, // the thousands grouping: a no-op in the C locale
                    Some(b'#') => {
                        alt = true;
                        i += 1;
                    }
                    _ => break,
                }
            }
            // width
            let mut width: usize = 0;
            while raw.get(i).copied().is_some_and(is_digit) {
                width = width
                    .saturating_mul(10)
                    .saturating_add(usize::from(raw[i] - b'0'));
                i += 1;
            }
            // precision
            let mut prec: Option<usize> = None;
            if raw.get(i) == Some(&b'.') {
                i += 1;
                let mut p = 0usize;
                while raw.get(i).copied().is_some_and(is_digit) {
                    p = p
                        .saturating_mul(10)
                        .saturating_add(usize::from(raw[i] - b'0'));
                    i += 1;
                }
                prec = Some(p);
            }
            let ch = *raw.get(i).unwrap_or(&0);
            i += 1;
            // The value: `files_created` is an `int` in the reference and never negative
            // here (it is capped at `INT_MAX`), so `d`, `i` and `u` agree.
            let (radix, prefix, upper) = match ch {
                b'o' => (8, "0", false),
                b'x' => (16, "0x", false),
                b'X' => (16, "0X", true),
                _ => (10, "", false), // d, i, u
            };
            let mut digits = format_radix(num, radix, upper);
            // precision: minimum digits; a precision of 0 with the value 0 renders nothing
            // (`%.0d` of 0 → "", measured).
            if let Some(p) = prec {
                while digits.len() < p {
                    digits.insert(0, '0');
                }
                if p == 0 && num == 0 {
                    digits.clear();
                }
            }
            // alternative-form prefix (`%#o`, `%#x`, `%#X`): only for a nonzero value, as
            // C requires and GNU 9.4 prints (`%#x` of 0 → "0", of 1 → "0x1", measured).
            if alt && num != 0 && !digits.is_empty() && !prefix.is_empty() {
                digits = format!("{prefix}{digits}");
            }
            // padding: `-` left-aligns; a `0` flag zero-pads unless a precision is given
            // (C: the precision wins for `d`/`i`/`u`); the width otherwise pads with spaces.
            let zero_pad = zero && prec.is_none() && !left;
            if digits.len() < width {
                let pad = width - digits.len();
                if left {
                    out.extend(digits.as_bytes());
                    out.resize(out.len() + pad, b' ');
                } else if zero_pad {
                    out.resize(out.len() + pad, b'0');
                    out.extend(digits.as_bytes());
                } else {
                    out.resize(out.len() + pad, b' ');
                    out.extend(digits.as_bytes());
                }
            } else {
                out.extend(digits.as_bytes());
            }
        }
        out
    }
}

/// `num` in base `radix`, upper-case letters when `upper`.
fn format_radix(num: u64, radix: u32, upper: bool) -> String {
    if num == 0 {
        return "0".to_string();
    }
    let mut s = Vec::new();
    let mut n = num;
    while n > 0 {
        let d = (n % u64::from(radix)) as u8;
        s.push(if d < 10 {
            b'0' + d
        } else if upper {
            b'A' + d - 10
        } else {
            b'a' + d - 10
        });
        n /= u64::from(radix);
    }
    s.reverse();
    // Every byte pushed above is ASCII (< 0x80), so widening each to a `char` is exact.
    s.iter().map(|&b| b as char).collect()
}

/// The default name suffix: `sprintf ("%0*d", digits, num)` (`csplit.c:937`).
pub fn render_default(num: u64, digits: u64) -> Vec<u8> {
    let d = format_radix(num, 10, false);
    if d.len() as u64 >= digits {
        d.into_bytes()
    } else {
        let mut v = vec![b'0'; (digits - d.len() as u64) as usize];
        v.extend(d.into_bytes());
        v
    }
}

#[derive(Clone, Debug)]
pub struct CsplitArgs {
    /// `-f`: the output name prefix (`xx` by default).
    pub prefix: OsString,
    /// `-n`: the number of digits in the default names (2 by default).
    pub digits: u64,
    /// `-b`: the format of the output names, validated (`None` for the default).
    pub suffix: Option<SuffixFormat>,
    /// The widest the `-b` format renders a name suffix (0 without `-b`).
    pub suffix_max: u64,
    /// `-k`: keep the files an error leaves behind.
    pub keep_files: bool,
    /// `--suppress-matched`.
    pub suppress_matched: bool,
    /// `-s`/`-q`: do not print the piece sizes.
    pub suppress_count: bool,
    /// `-z`: leave out the empty pieces.
    pub elide: bool,
    /// The input operand (`-` for the stage input).
    pub input: OsString,
    /// The patterns, at least one.
    pub patterns: Vec<OsString>,
    pub display: Option<Display>,
}

// -----------------------------------------------------------------------------
// command()
// -----------------------------------------------------------------------------

// upstream: src/uu/csplit/src/cli.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69, adapted:
// GNU's `long_options` order and optstring `f:b:kn:sqz` (`csplit.c:186-199`, 04 §2);
// English help text in place of uucore's localized strings; the operands carry no
// `default_value`, since `parse` owns the defaults and the missing-operand messages.
pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("csplit")
        .about("Split a file into pieces, printing the sizes of the pieces.")
        .override_usage("csplit [OPTION]... FILE PATTERN...")
        .help_template("{usage-heading} {usage}\n\n{about-with-newline}\n{options}\n{after-help}")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .args_override_self(true)
        .infer_long_args(true)
        // GNU's `long_options` order (`csplit.c:186-199`): it is the order an ambiguous
        // abbreviation lists its candidates in.
        .arg(
            Arg::new(DIGITS)
                .short('n')
                .long(DIGITS)
                .value_name("DIGITS")
                .action(ArgAction::Set)
                .num_args(1)
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString))
                .help("use specified number of digits instead of 2"),
        )
        .arg(
            Arg::new(QUIET)
                .short('q')
                .long(QUIET)
                .action(ArgAction::SetTrue)
                .help("do not print counts of output file sizes"),
        )
        .arg(
            Arg::new(SILENT)
                .short('s')
                .long(SILENT)
                .action(ArgAction::SetTrue)
                .help("do not print counts of output file sizes"),
        )
        .arg(
            Arg::new(KEEP_FILES)
                .short('k')
                .long(KEEP_FILES)
                .action(ArgAction::SetTrue)
                .help("do not remove output files on errors"),
        )
        .arg(
            Arg::new(ELIDE_EMPTY_FILES)
                .short('z')
                .long(ELIDE_EMPTY_FILES)
                .action(ArgAction::SetTrue)
                .help("suppress empty output files"),
        )
        .arg(
            Arg::new(PREFIX)
                .short('f')
                .long(PREFIX)
                .value_name("PREFIX")
                .action(ArgAction::Set)
                .num_args(1)
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString))
                .help("use PREFIX instead of 'xx'"),
        )
        .arg(
            Arg::new(SUFFIX_FORMAT)
                .short('b')
                .long(SUFFIX_FORMAT)
                .value_name("FORMAT")
                .action(ArgAction::Set)
                .num_args(1)
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString))
                .help("use sprintf FORMAT instead of %02d"),
        )
        .arg(
            Arg::new(SUPPRESS_MATCHED)
                .long(SUPPRESS_MATCHED)
                .action(ArgAction::SetTrue)
                .help("suppress the lines matching PATTERN"),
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
            Arg::new(OPERANDS)
                .action(ArgAction::Append)
                .num_args(0..)
                .value_parser(value_parser!(OsString)),
        )
        .after_help(AFTER_HELP)
}

const AFTER_HELP: &str = "\n\
Each PATTERN may be:\n\
  INTEGER            copy up to but not including specified line number\n\
  /REGEXP/[OFFSET]   copy up to but not including a matching line\n\
  %REGEXP%[OFFSET]   skip to, but not including a matching line\n\
  {INTEGER}          repeat the previous pattern specified number of times\n\
  {*}                repeat the previous pattern as many times as possible\n\
\n\
A line OFFSET is an integer optionally preceded by '+' or '-'\n\
";

/// The text of `csplit --help` (stdout, exit 0): GNU coreutils 9.4's, byte for byte (spec
/// card §2).
pub fn help_text() -> String {
    GNU_HELP.to_string()
}

/// The text of `csplit --version`: the core's (08 §2, api-0.137): GNU coreutils 9.4 in GNU's
/// shape, then gvnix's licence block; this applet's own version is `--gvnix-version`.
pub fn version_text() -> String {
    gvnix_applet_api::version_text(&<crate::Csplit as gvnix_applet_api::AppletImpl>::META)
}

const GNU_HELP: &str = "\
Usage: csplit [OPTION]... FILE PATTERN...
Output pieces of FILE separated by PATTERN(s) to files 'xx00', 'xx01', ...,
and output byte counts of each piece to standard output.

Read standard input if FILE is -

Mandatory arguments to long options are mandatory for short options too.
  -b, --suffix-format=FORMAT  use sprintf FORMAT instead of %02d
  -f, --prefix=PREFIX        use PREFIX instead of 'xx'
  -k, --keep-files           do not remove output files on errors
      --suppress-matched     suppress the lines matching PATTERN
  -n, --digits=DIGITS        use specified number of digits instead of 2
  -s, --quiet, --silent      do not print counts of output file sizes
  -z, --elide-empty-files    suppress empty output files
      --help        display this help and exit
      --version     output version information and exit

Each PATTERN may be:
  INTEGER            copy up to but not including specified line number
  /REGEXP/[OFFSET]   copy up to but not including a matching line
  %REGEXP%[OFFSET]   skip to, but not including a matching line
  {INTEGER}          repeat the previous pattern specified number of times
  {*}                repeat the previous pattern as many times as possible

A line OFFSET is an integer optionally preceded by '+' or '-'

GNU coreutils online help: <https://www.gnu.org/software/coreutils/>
Report any translation bugs to <https://translationproject.org/team/>
Full documentation <https://www.gnu.org/software/coreutils/csplit>
or available locally via: info '(coreutils) csplit invocation'
";

// -----------------------------------------------------------------------------
// The option loop
// -----------------------------------------------------------------------------

/// The two shapes of a GNU argument-loop failure (08 §2: match both).
enum Stop {
    /// `error (0, 0, …)` then `usage (EXIT_FAILURE)`: the message, then the `Try 'csplit
    /// --help' for more information.` line, exit 1.
    Usage(String),
    /// `error (EXIT_FAILURE, …)`: one message, exit 1, and no `Try` line.
    Refused(String),
}

/// What the loop keeps (`csplit.c:1310-1360`).
struct Scan {
    prefix: OsString,
    /// `digits` as `-n` set it; `None` is the default of 2 (`csplit.c:140`). `-n 0` is a
    /// real 0, which the reference renders with `sprintf ("%0*d", 0, …)` (no padding).
    digits: Option<u64>,
    suffix_raw: Option<Vec<u8>>,
    keep_files: bool,
    suppress_matched: bool,
    suppress_count: bool,
    elide: bool,
    display: Option<Display>,
    operands: Vec<OsString>,
    stopped: Option<Stop>,
}

fn new_scan() -> Scan {
    Scan {
        prefix: OsString::from("xx"),
        digits: None,
        suffix_raw: None,
        keep_files: false,
        suppress_matched: false,
        suppress_count: false,
        elide: false,
        display: None,
        operands: Vec::new(),
        stopped: None,
    }
}

// The getopt model of `command()`: a pure function of it, built once per process (04 §7
// forbids `static mut` and mutable global state, not a memo of an immutable value).
fn opt_table() -> &'static OptTable {
    static TABLE: std::sync::OnceLock<OptTable> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| OptTable::new(&command()))
}

/// GNU's `quote (arg)`: the locale's quoting of the argument's own bytes.
fn gnu_quote(value: &[u8]) -> String {
    quote_name(
        crate::platform::os_from_bytes(value).as_os_str(),
        QuoteStyle::Locale,
    )
}

/// glibc's ambiguity message: the candidates in the order the applet declares them, which
/// is GNU's `long_options` order here (04 §2).
fn ambiguous(key: String, cands: Vec<String>) -> String {
    let mut parts: Vec<String> = Vec::new();
    for c in cands {
        parts.push(format!("'--{x}'", x = c));
    }
    format!(
        "option '--{k}' is ambiguous; possibilities: {p}",
        k = key,
        p = parts.join(" ")
    )
}

/// `xdectoimax (optarg, 0, DIGITS_MAX, "", "invalid number", 0)` (`csplit.c:1330-1331`):
/// an optional sign, then digits, all of it consumed, within `[0, DIGITS_MAX]`. The
/// failure messages are gnulib's: `invalid number: <quoted>` and, when the conversion set
/// `errno`, `: <strerror>`. Measured on GNU 9.4 (`-n x` → `invalid number: ‘x’`,
/// `-n -1` → `…: Numerical result out of range`, `-n 2147483648` →
/// `…: Value too large for defined data type`).
fn parse_digits(value: &[u8]) -> Result<u64, String> {
    let mut i = 0;
    // gnulib skips whitespace, then reads an optional sign.
    while i < value.len() && is_c_space(value[i]) {
        i += 1;
    }
    let mut negative = false;
    if i < value.len() && (value[i] == b'-' || value[i] == b'+') {
        negative = value[i] == b'-';
        i += 1;
    }
    let start = i;
    let mut n: u64 = 0;
    while i < value.len() && value[i].is_ascii_digit() {
        n = n
            .saturating_mul(10)
            .saturating_add(u64::from(value[i] - b'0'));
        i += 1;
    }
    if i == start || i != value.len() {
        // No digits at all, or something left over: `errno` stays 0.
        return Err("invalid number: ".to_string() + &gnu_quote(value));
    }
    if negative && n != 0 {
        // `xstrtoimax` of a negative value below the minimum of 0: `ERANGE` (measured:
        // `-n -1` → `Numerical result out of range`). `-0` is 0 and fine.
        return Err(format!(
            "invalid number: {}: Numerical result out of range",
            gnu_quote(value)
        ));
    }
    if n > DIGITS_MAX {
        return Err(format!(
            "invalid number: {}: Value too large for defined data type",
            gnu_quote(value)
        ));
    }
    Ok(n)
}

/// C `isspace`, as gnulib's parsers use it.
fn is_c_space(c: u8) -> bool {
    c == 0x20 || c == 0x09 || c == 0x0a || c == 0x0b || c == 0x0c || c == 0x0d
}

/// Replays the reference's option loop over the arguments, in glibc's order: the messages
/// and the exit status are `csplit.c`'s, not clap's (see the note above `command`). Long
/// names are resolved with the core's own getopt model, which is what makes an
/// abbreviation behave as `getopt_long` does (04 §2).
fn scan(args: &[OsString]) -> Scan {
    let table = opt_table();
    let mut s = new_scan();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        i += 1;
        let b = a.as_encoded_bytes();
        // glibc's own wording quotes the argument as typed.
        let tok = String::from_utf8_lossy(b); // lint: allow(lossy) glibc messages
        if b == b"--" {
            // glibc's end of options: everything after it is an operand. Measured:
            // `csplit s -- -4` reads `-4` as a pattern.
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
                    s.stopped = Some(Stop::Usage(ambiguous(key.to_string(), c)));
                    return s;
                }
                LongMatch::None => {
                    s.stopped = Some(Stop::Usage(format!("unrecognized option '{tok}'")));
                    return s;
                }
            };
            match (kind, inline) {
                (ValueKind::None, Some(_)) => {
                    s.stopped = Some(Stop::Usage(format!(
                        "option '--{full}' doesn't allow an argument"
                    )));
                    return s;
                }
                (ValueKind::None, None) => {
                    if !apply_long(&mut s, &full, None) {
                        return s;
                    }
                }
                (ValueKind::Required, Some(v)) => {
                    if !apply_long(&mut s, &full, Some(v)) {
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
                    if !apply_long(&mut s, &full, Some(v)) {
                        return s;
                    }
                }
                (ValueKind::Optional, _) => {
                    // csplit has no optional-value option; unreachable.
                    if !apply_long(&mut s, &full, None) {
                        return s;
                    }
                }
            }
            continue;
        }
        let Some(cluster) = b.strip_prefix(b"-").filter(|c| !c.is_empty()) else {
            // an operand: glibc's getopt permutes them to the end, so `csplit in 4` still
            // reads the option after the operand.
            s.operands.push(a.clone());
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
                    if !apply_short(&mut s, c, None) {
                        return s;
                    }
                    k += 1;
                }
                Some(ValueKind::Required) => {
                    let value: &[u8] = if k + 1 < cluster.len() {
                        // `-b5`, and `-b=5` is the value `=5` exactly as glibc reads it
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
                Some(ValueKind::Optional) => {
                    // csplit's optstring gives no short option an optional argument.
                    if !apply_short(&mut s, c, None) {
                        return s;
                    }
                    k += 1;
                }
            }
        }
    }
    s
}

/// A short option, at its position in the loop (`csplit.c:1322-1358`).
fn apply_short(s: &mut Scan, c: char, value: Option<&[u8]>) -> bool {
    match c {
        'f' => {
            s.prefix = crate::platform::os_from_bytes(value.unwrap_or_default());
            true
        }
        'b' => {
            s.suffix_raw = Some(value.unwrap_or_default().to_vec());
            true
        }
        'k' => {
            s.keep_files = true;
            true
        }
        'n' => set_digits(s, value.unwrap_or_default()),
        's' | 'q' => {
            s.suppress_count = true;
            true
        }
        'z' => {
            s.elide = true;
            true
        }
        _ => true,
    }
}

/// A long option, by the full name the core's model resolved it to.
fn apply_long(s: &mut Scan, name: &str, value: Option<&[u8]>) -> bool {
    use options::*;
    match name {
        DIGITS => set_digits(s, value.unwrap_or_default()),
        QUIET | SILENT => {
            s.suppress_count = true;
            true
        }
        KEEP_FILES => {
            s.keep_files = true;
            true
        }
        ELIDE_EMPTY_FILES => {
            s.elide = true;
            true
        }
        PREFIX => {
            s.prefix = crate::platform::os_from_bytes(value.unwrap_or_default());
            true
        }
        SUFFIX_FORMAT => {
            s.suffix_raw = Some(value.unwrap_or_default().to_vec());
            true
        }
        SUPPRESS_MATCHED => {
            s.suppress_matched = true;
            true
        }
        HELP => {
            s.display = Some(Display::Help);
            false
        }
        VERSION => {
            s.display = Some(Display::Version);
            false
        }
        _ => true,
    }
}

/// `case 'n'` (`csplit.c:1330-1331`): the digits, refused at their own position with the
/// `Try` line nowhere in sight (`error (EXIT_FAILURE, …)`).
fn set_digits(s: &mut Scan, value: &[u8]) -> bool {
    match parse_digits(value) {
        Ok(n) => {
            s.digits = Some(n);
            true
        }
        Err(msg) => {
            s.stopped = Some(Stop::Refused(msg));
            false
        }
    }
}

/// `csplit.c`'s answer to the arguments: the option loop above, then the defaults, the
/// operand check, the suffix-format validation and the name-buffer size, in the
/// reference's order (`csplit.c:1361-1394`).
pub fn parse(m: &clap::ArgMatches, c: &ParseCtx) -> Result<CsplitArgs, UsageError> {
    let _ = m; // the values come from the replay above; see the note at the top of this file
    let s = scan(&c.args);
    if let Some(stop) = &s.stopped {
        match stop {
            Stop::Usage(msg) => {
                // `error (0, 0, …)` + `usage (EXIT_FAILURE)`: exit 1, with the `Try` line.
                return Err(UsageError::new(msg.clone()));
            }
            Stop::Refused(msg) => {
                // `error (EXIT_FAILURE, …)`: one message, exit 1, no `Try` line.
                return Err(UsageError::fatal(msg.clone(), 1));
            }
        }
    }
    if let Some(d) = s.display {
        return Ok(with_display(d));
    }
    // The operands (`csplit.c:1361-1369`): FILE then at least one PATTERN. glibc permutes
    // argv, so `argv[argc - 1]` is the last operand as given.
    if s.operands.len() < 2 {
        let msg = if s.operands.is_empty() {
            "missing operand".to_string()
        } else {
            format!(
                "missing operand after {q}",
                q = gnu_quote(s.operands[s.operands.len() - 1].as_encoded_bytes())
            )
        };
        return Err(UsageError::new(msg));
    }
    // The suffix format, validated where the reference validates it (`max_out`, before the
    // input is opened; measured: `-b x nosuch 'x'` reports the format, not the file).
    let (suffix, suffix_max) = match &s.suffix_raw {
        Some(raw) => match validate_format(raw) {
            Ok((f, max)) => (Some(f), max),
            Err(msg) => return Err(UsageError::fatal(msg, 1)),
        },
        None => (None, 0),
    };
    // The name buffer's size (`csplit.c:1371-1379`): the prefix plus the widest suffix
    // plus the NUL. The reference `ximalloc`s it and dies with `memory exhausted` when the
    // allocation fails; the same answer stands in for a size no machine would hold
    // (`NOTES.md` §"Suffix sizes"; measured: `-b '%99999999999d'` → `memory exhausted`).
    let prefix_len = s.prefix.as_encoded_bytes().len() as u64;
    let max_digit_string_len = if suffix.is_some() {
        suffix_max
    } else {
        INT_STRLEN_BOUND.max(s.digits.unwrap_or(DEFAULT_DIGITS))
    };
    let filename_size = prefix_len
        .checked_add(max_digit_string_len)
        .and_then(|x| x.checked_add(1));
    if filename_size.is_none_or(|x| x > 1 << 32) {
        return Err(UsageError::fatal("memory exhausted".to_string(), 1));
    }
    let digits = s.digits.unwrap_or(DEFAULT_DIGITS);
    let input = s.operands[0].clone();
    let patterns = s.operands[1..].to_vec();
    Ok(CsplitArgs {
        prefix: s.prefix,
        digits,
        suffix,
        suffix_max: max_digit_string_len,
        keep_files: s.keep_files,
        suppress_matched: s.suppress_matched,
        suppress_count: s.suppress_count,
        elide: s.elide,
        input,
        patterns,
        display: None,
    })
}

/// The arguments of a `--help`/`--version` run: the defaults, and nothing else looked at.
fn with_display(d: Display) -> CsplitArgs {
    CsplitArgs {
        prefix: OsString::from("xx"),
        digits: DEFAULT_DIGITS,
        suffix: None,
        suffix_max: 0,
        keep_files: false,
        suppress_matched: false,
        suppress_count: false,
        elide: false,
        input: OsString::from("-"),
        patterns: Vec::new(),
        display: Some(d),
    }
}

#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "csplit".into(),
        args: args.iter().map(OsString::from).collect(),
        ..Default::default()
    }
}

/// What the core does with the arguments: its glibc model first, then clap, then
/// `parse` with the raw arguments in `ParseCtx` (04 §2, api-0.3).
#[cfg(test)]
pub(crate) fn parsed(argv: &[&str]) -> Result<CsplitArgs, UsageError> {
    let cmd = command();
    let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
    // The core owns this report: `<prog>: <glibc's message>`, the `Try` line, and the
    // applet's usage status (04 §2, api-0.3).
    if let Err(e) = OptTable::new(&cmd).validate(&raw) {
        return Err(UsageError::new(e.to_string()));
    }
    match cmd.try_get_matches_from(std::iter::once("csplit").chain(argv.iter().copied())) {
        // A clap failure means the core's model of glibc and clap disagreed; the
        // message below is the one the stage prints, with the `Try` line and the
        // usage status (04 §2).
        Err(e) => Err(UsageError::new(e.to_string())),
        Ok(m) => parse(&m, &ctx_for(argv)),
    }
}

/// A run whose arguments are accepted.
#[cfg(test)]
pub(crate) fn a(argv: &[&str]) -> CsplitArgs {
    parsed(argv).expect("parse")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The usage error of a run whose arguments are rejected, exactly as the reference
    /// words it: `<message>` and, when the reference printed one, the `Try` line.
    fn err(argv: &[&str]) -> String {
        match parsed(argv) {
            Ok(_) => "".to_string(),
            Err(e) => {
                let mut m = e.message;
                if e.hint {
                    m += "\nTry 'csplit --help' for more information.";
                }
                m
            }
        }
    }

    /// The exit status of a rejected argument vector.
    fn code(argv: &[&str]) -> u8 {
        match parsed(argv) {
            Ok(_) => 0,
            Err(e) => e.code.unwrap_or(1),
        }
    }

    /// `INT_STRLEN_BOUND(int)` is `(bits + 2) / 3 + 1` with truncating division (the C
    /// macro), which for `bits == 32` is `bits.div_ceil(3) + 1`. This pins the value: the
    /// suffix-width heuristic must not change by a refactor (job 280: div_ceil rewrite).
    #[test]
    fn int_strlen_bound_is_twelve() {
        assert_eq!(INT_STRLEN_BOUND, 12);
    }

    #[test]
    fn defaults_are_two_digits_of_xx() {
        let x = a(&["s", "4"]);
        assert_eq!(x.prefix, OsString::from("xx"));
        assert_eq!(x.digits, DEFAULT_DIGITS);
        assert!(x.suffix.is_none());
        assert!(!x.keep_files);
        assert!(!x.suppress_matched);
        assert!(!x.suppress_count);
        assert!(!x.elide);
        assert_eq!(x.input, OsString::from("s"));
        assert_eq!(x.patterns, vec![OsString::from("4")]);
        assert_eq!(x.display, None);
    }

    #[test]
    fn options_set_their_fields() {
        let x = a(&[
            "-f", "pre", "-n", "3", "-b", "%03d.txt", "-k", "-s", "-z", "s", "4",
        ]);
        assert_eq!(x.prefix, OsString::from("pre"));
        assert_eq!(x.digits, 3);
        assert!(x.suffix.is_some());
        assert!(x.keep_files);
        assert!(x.suppress_count);
        assert!(x.elide);
        let x = a(&["--suppress-matched", "--quiet", "s", "/1/"]);
        assert!(x.suppress_matched);
        assert!(x.suppress_count);
        let x = a(&["--silent", "s", "1"]);
        assert!(x.suppress_count);
    }

    #[test]
    fn the_help_and_version_short_circuit() {
        assert_eq!(a(&["--help"]).display, Some(Display::Help));
        assert_eq!(a(&["--version"]).display, Some(Display::Version));
        // glibc prints from inside the loop: nothing after is looked at. `-k` is a valid
        // option here so clap accepts the pair; an invalid option after `--help` is the
        // core's registry business (it cuts the run at the help), not this layer's.
        assert_eq!(a(&["--help", "-k"]).display, Some(Display::Help));
        assert_eq!(
            err(&["-Q", "--help"]),
            "invalid option -- 'Q'\nTry 'csplit --help' for more information."
        );
    }

    #[test]
    fn missing_operands() {
        assert_eq!(
            err(&[]),
            "missing operand\nTry 'csplit --help' for more information."
        );
        assert_eq!(
            err(&["s"]),
            "missing operand after ‘s’\nTry 'csplit --help' for more information."
        );
        assert_eq!(
            err(&["s", "-k"]),
            "missing operand after ‘s’\nTry 'csplit --help' for more information."
        );
        assert_eq!(code(&[]), 1);
    }

    #[test]
    fn unknown_options() {
        assert_eq!(
            err(&["-Q", "s", "1"]),
            "invalid option -- 'Q'\nTry 'csplit --help' for more information."
        );
        assert_eq!(
            err(&["--nope", "s", "1"]),
            "unrecognized option '--nope'\nTry 'csplit --help' for more information."
        );
        // `--prefix` at the end with no value: glibc's "requires an argument".
        assert_eq!(
            err(&["--prefix"]),
            "option '--prefix' requires an argument\nTry 'csplit --help' for more information."
        );
        // `-b` takes the next argument, even one that looks like an option.
        let x = a(&["-b", "%03d.txt", "s", "1"]);
        assert!(x.suffix.is_some());
    }

    #[test]
    fn digits_are_refused_at_their_position() {
        assert_eq!(err(&["-n", "x", "s", "2"]), "invalid number: ‘x’");
        assert_eq!(err(&["-n", "", "s", "2"]), "invalid number: ‘’");
        assert_eq!(
            err(&["-n", "-1", "s", "2"]),
            "invalid number: ‘-1’: Numerical result out of range"
        );
        assert_eq!(
            err(&["-n", "2147483648", "s", "2"]),
            "invalid number: ‘2147483648’: Value too large for defined data type"
        );
        // No `Try` line: `error (EXIT_FAILURE, …)`.
        assert_eq!(code(&["-n", "x", "s", "2"]), 1);
        assert_eq!(a(&["-n", "2147483647", "s", "2"]).digits, i32::MAX as u64);
        assert_eq!(a(&["-n", " 2", "s", "2"]).digits, 2);
        assert_eq!(a(&["-n", "+2", "s", "2"]).digits, 2);
        assert_eq!(a(&["-n", "0", "s", "2"]).digits, 0);
    }

    #[test]
    fn suffix_formats_the_reference_accepts() {
        for f in [
            "%d", "%i", "%u", "%o", "%x", "%X", "%02d", "%03d.txt", "%5d", "%-5d", "%.3d", "%2.5d",
            "%#o", "%#x", "%#X", "%'d", "a%db", "%d%%", "%%%d", "%0d",
        ] {
            assert!(validate_format(f.as_bytes()).is_ok(), "{f}");
        }
    }

    #[test]
    fn suffix_formats_the_reference_refuses() {
        let cases: &[(&str, &str)] = &[
            ("x", "missing % conversion specification in suffix"),
            ("%%", "missing % conversion specification in suffix"),
            ("%%d", "missing % conversion specification in suffix"),
            ("%", "missing conversion specifier in suffix"),
            ("%#", "missing conversion specifier in suffix"),
            ("%-", "missing conversion specifier in suffix"),
            ("%s", "invalid conversion specifier in suffix: s"),
            ("%h", "invalid conversion specifier in suffix: h"),
            (" %#d", "invalid flags in conversion specification: %#d"),
            (" %#i", "invalid flags in conversion specification: %#i"),
            (" %#u", "invalid flags in conversion specification: %#u"),
            ("%'o", "invalid flags in conversion specification: %'o"),
            ("%d%", "too many % conversion specifications in suffix"),
            ("%dabc%d", "too many % conversion specifications in suffix"),
            ("%%%%d", "missing % conversion specification in suffix"),
        ];
        for (f, msg) in cases {
            assert_eq!(
                validate_format(f.as_bytes()).err().as_deref(),
                Some(*msg),
                "{f}"
            );
        }
    }

    #[test]
    fn the_rendering_matches_the_reference() {
        // Measured with `cargo xtask gnu-run csplit -- -b <fmt> s 4` (pieces 0 and 1).
        let f = |fmt: &str| validate_format(fmt.as_bytes()).unwrap().0;
        assert_eq!(f("%d").render(0), b"0");
        assert_eq!(f("%d").render(1), b"1");
        assert_eq!(f("%02d").render(0), b"00");
        assert_eq!(f("%5d").render(0), b"    0");
        assert_eq!(f("%-5d").render(0), b"0    ");
        assert_eq!(f("%.3d").render(1), b"001");
        assert_eq!(f("%.0d").render(0), b"");
        assert_eq!(f("%.5d").render(0), b"00000");
        assert_eq!(f("%5.2d").render(0), b"   00");
        assert_eq!(f("%2.5d").render(0), b"00000");
        assert_eq!(f("%#o").render(1), b"01");
        assert_eq!(f("%#x").render(1), b"0x1");
        assert_eq!(f("%#X").render(1), b"0X1");
        assert_eq!(f("%#x").render(0), b"0");
        assert_eq!(f("%d%%").render(0), b"0%");
        assert_eq!(f("%%%d").render(0), b"%0");
        assert_eq!(f("a%db").render(0), b"a0b");
        assert_eq!(f("%03d.txt").render(7), b"007.txt");
        // The `'` flag is a no-op in the C locale (measured: 1001 pieces are xx0…xx1000).
        assert_eq!(f("%'d").render(1000), b"1000");
    }

    #[test]
    fn the_default_suffix_is_zero_padded() {
        assert_eq!(render_default(0, 2), b"00");
        assert_eq!(render_default(1, 2), b"01");
        assert_eq!(render_default(7, 5), b"00007");
        assert_eq!(render_default(0, 0), b"0");
        assert_eq!(render_default(100, 2), b"100");
    }

    #[test]
    fn a_huge_suffix_is_refused_as_memory_exhausted() {
        // The reference's `ximalloc` of a 100 GB name buffer fails (measured on GNU 9.4).
        assert_eq!(err(&["-b", "%99999999999d", "s", "4"]), "memory exhausted");
        assert_eq!(code(&["-b", "%99999999999d", "s", "4"]), 1);
    }

    #[test]
    fn the_end_of_options_makes_everything_after_it_an_operand() {
        let x = a(&["s", "--", "-4"]);
        assert_eq!(x.patterns, vec![OsString::from("-4")]);
        let x = a(&["--", "s", "4"]);
        assert_eq!(x.input, OsString::from("s"));
        assert_eq!(x.patterns, vec![OsString::from("4")]);
    }
}
