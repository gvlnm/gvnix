//! `split`'s arguments: the option model (04 §2) and the values (`split.c`'s option loop).

use gvnix_applet_api::getopt::{LongMatch, OptTable, ValueKind};
use gvnix_applet_api::gnu::SuffixAlphabet;
use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2). `command()` starts from upstream `uu_app()`
// (`src/uu/split/src/cli.rs`), with the long options in GNU's `long_options` order
// (`split.c:141-155`) so the core's glibc model lists the candidates of an ambiguous
// abbreviation in the reference's order:
//   bytes, lines, line-bytes, number, elide-empty-files, unbuffered, suffix-length,
//   additional-suffix, numeric-suffixes, hex-suffixes, filter, verbose, separator.
// GNU's optstring is `"0123456789C:a:b:del:n:t:ux"` (`split.c:1370`): the ten digits are
// options (`-22` is the obsolete `-l 22`, whose digits may sit in a cluster with other
// short options, as in `-x300e`), and `-d`/`-x` take no argument there — only the long
// `--numeric-suffixes`/`--hex-suffixes` take an optional one.
//
// No value comes from clap's matches: `parse` replays the arguments over `ctx.args` with
// the core's own getopt model (`scan`), because GNU's messages and exit codes are not
// clap's: `split -b x` prints one line and exits 1 with no `Try …` line, `split -l 2
// -b 3` prints two lines and exits 1, and a third operand names `extra operand`.

/// Argument ids: upstream's from `src/uu/split/src/cli.rs`, except `help`/`version`,
/// which the core recognises as glibc's option-loop exit points (04 §2).
mod options {
    pub const BYTES: &str = "bytes";
    pub const LINES: &str = "lines";
    pub const LINE_BYTES: &str = "line-bytes";
    pub const NUMBER: &str = "number";
    pub const ELIDE: &str = "elide-empty-files";
    pub const UNBUFFERED: &str = "unbuffered";
    pub const SUFFIX_LENGTH: &str = "suffix-length";
    pub const ADDITIONAL_SUFFIX: &str = "additional-suffix";
    pub const NUMERIC_SUFFIXES: &str = "numeric-suffixes";
    /// The short `-d`, which takes no argument in glibc's optstring.
    pub const NUMERIC_SHORT: &str = "numeric-suffixes-short";
    pub const HEX_SUFFIXES: &str = "hex-suffixes";
    pub const HEX_SHORT: &str = "hex-suffixes-short";
    pub const FILTER: &str = "filter";
    pub const VERBOSE: &str = "verbose";
    pub const SEPARATOR: &str = "separator";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
    pub const FILE: &str = "file";
}

/// `--help`/`--version`: glibc prints from inside the option loop and exits, so nothing
/// after them is looked at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// The way the input is cut up (`split.c`'s `enum Split_type`, 128-131).
#[derive(Clone, Debug, PartialEq)]
pub enum Strat {
    /// `-l NUMBER`, and the obsolete `-N`: NUMBER lines per file.
    Lines,
    /// `-b SIZE`: SIZE bytes per file.
    Bytes,
    /// `-C SIZE`: at most SIZE bytes of whole lines per file.
    LineBytes,
    /// `-n CHUNKS`: a number of chunks, one of [`NumberType`].
    Number,
}

/// The sub-strategies of `-n CHUNKS` (`type_chunk_bytes`, `type_chunk_lines`, `type_rr`
/// with `k_units`, `split.c:1418-1428`).
#[derive(Clone, Debug, PartialEq)]
pub enum NumberType {
    /// `N`: split into N files based on the size of the input.
    Chunks,
    /// `K/N`: output the Kth of N size chunks to stdout.
    KthChunks,
    /// `l/N`: split into N files without splitting lines.
    LineChunks,
    /// `l/K/N`: output the Kth of N line chunks to stdout.
    KthLineChunks,
    /// `r/N`: split into N files by round robin.
    RoundRobin,
    /// `r/K/N`: output the Kth of N round-robin chunks to stdout.
    KthRoundRobin,
}

/// The shape of the output names (spec card §2: `-a`, `-d`, `-x`, `--numeric-suffixes=`,
/// `--hex-suffixes=`, `--additional-suffix`), exactly as the core's `gnu::SuffixGen` takes
/// them: `length` is `None` for GNU's default of 2 with automatic widening, and otherwise
/// the fixed length GNU settled on — the user's `-a N`, or the width `-n` pre-computes
/// (`set_suffix_length`, `split.c:166-208`).
#[derive(Clone, Debug)]
pub struct SuffixSpec {
    pub alphabet: SuffixAlphabet,
    pub length: Option<usize>,
    /// `--numeric-suffixes=FROM`/`--hex-suffixes=FROM`, with GNU's leading zeros removed
    /// (`split.c:1481-1489`). An empty value becomes `None` together with a fixed length,
    /// which is how the reference reads it (`--numeric-suffixes=` starts at `x00`).
    pub start: Option<String>,
    /// `start` as a number, for the one place a count of names is asked of it
    /// (`run::names_ahead`). The reference reads the option in base 10 and builds the
    /// suffix digits from it the same way (`split.c:184`, `432`), which is why a
    /// `--hex-suffixes=` value with letters has no number here and is answered where it
    /// always was, at the name that cannot be made.
    pub start_value: Option<u64>,
    pub additional: Option<OsString>,
}

#[derive(Clone, Debug)]
pub struct SplitArgs {
    pub strat: Strat,
    /// The `-n` sub-strategy, meaningful only with [`Strat.Number`].
    pub number: NumberType,
    /// `n_units`: lines per file, bytes per file, or the number of chunks.
    pub n_units: u64,
    /// `k_units`: the K of `K/N`, `l/K/N`, `r/K/N`; 0 means none was given.
    pub k_units: u64,
    pub suffix: SuffixSpec,
    /// The input operand, `-` for the stage input (`infile`).
    pub input: OsString,
    /// The output prefix (`outbase`), `x` by default.
    pub prefix: OsString,
    pub elide: bool,
    /// `eolchar`: the record separator, `\n` unless `-t` says otherwise.
    pub eol: u8,
    pub verbose: bool,
    /// `-u`: accepted. It makes GNU write through the descriptor instead of the `FILE*`
    /// for `-n r/…`; the bytes are the same either way (`split.c:905-935`).
    pub unbuffered: bool,
    pub display: Option<Display>,
}

// -----------------------------------------------------------------------------
// command()
// -----------------------------------------------------------------------------

// upstream: src/uu/split/src/cli.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uu_app`),
// adapted: GNU's `long_options` order and optstring (04 §2); English help text in place of
// uucore's localized strings; `--io-blksize` dropped (not on the spec card); the ten digit
// options declared as glibc's optstring has them (upstream rewrites `-22` out of the
// arguments instead); `--filter` kept visible in `--help` but refused by `parse` (spec
// card §3); no `default_value` on the operands, since `parse` owns the defaults and
// `split - x` must read the stage input with `x` as the prefix.
pub fn command() -> clap::Command {
    use options::*;
    let mut cmd = clap::Command::new("split")
        .about("Split a file into pieces.")
        .override_usage("split [OPTION]... [FILE [PREFIX]]")
        .help_template("{usage-heading} {usage}\n\n{about-with-newline}\n{options}\n{after-help}")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .args_override_self(true)
        .infer_long_args(true)
        .arg(
            Arg::new(BYTES)
                .short('b')
                .long(BYTES)
                .value_name("SIZE")
                .action(ArgAction::Set)
                .num_args(1)
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString))
                .help("put SIZE bytes per output file"),
        )
        .arg(
            Arg::new(LINES)
                .short('l')
                .long(LINES)
                .value_name("NUMBER")
                .action(ArgAction::Set)
                .num_args(1)
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString))
                .help("put NUMBER lines/records per output file"),
        )
        .arg(
            Arg::new(LINE_BYTES)
                .short('C')
                .long(LINE_BYTES)
                .value_name("SIZE")
                .action(ArgAction::Set)
                .num_args(1)
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString))
                .help("put at most SIZE bytes of records per output file"),
        )
        .arg(
            Arg::new(NUMBER)
                .short('n')
                .long(NUMBER)
                .value_name("CHUNKS")
                .action(ArgAction::Set)
                .num_args(1)
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString))
                .help("generate CHUNKS output files; see explanation below"),
        )
        .arg(
            Arg::new(ELIDE)
                .short('e')
                .long(ELIDE)
                .action(ArgAction::SetTrue)
                .help("do not generate empty output files with '-n'"),
        )
        .arg(
            Arg::new(UNBUFFERED)
                .short('u')
                .long(UNBUFFERED)
                .action(ArgAction::SetTrue)
                .help("immediately copy input to output with '-n r/...'"),
        )
        .arg(
            Arg::new(SUFFIX_LENGTH)
                .short('a')
                .long(SUFFIX_LENGTH)
                .value_name("N")
                .action(ArgAction::Set)
                .num_args(1)
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString))
                .help("generate suffixes of length N (default 2)"),
        )
        .arg(
            Arg::new(ADDITIONAL_SUFFIX)
                .long(ADDITIONAL_SUFFIX)
                .value_name("SUFFIX")
                .action(ArgAction::Set)
                .num_args(1)
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString))
                .help("append an additional SUFFIX to file names"),
        )
        .arg(
            Arg::new(NUMERIC_SHORT)
                .short('d')
                .action(ArgAction::SetTrue)
                .help("use numeric suffixes starting at 0, not alphabetic"),
        )
        .arg(
            Arg::new(NUMERIC_SUFFIXES)
                .long(NUMERIC_SUFFIXES)
                .value_name("FROM")
                .action(ArgAction::Set)
                .num_args(0..=1)
                .require_equals(true)
                .value_parser(value_parser!(OsString))
                .help("same as -d, but allow setting the start value"),
        )
        .arg(
            Arg::new(HEX_SHORT)
                .short('x')
                .action(ArgAction::SetTrue)
                .help("use hex suffixes starting at 0, not alphabetic"),
        )
        .arg(
            Arg::new(HEX_SUFFIXES)
            .long(HEX_SUFFIXES)
                .value_name("FROM")
                .action(ArgAction::Set)
                .num_args(0..=1)
                .require_equals(true)
                .value_parser(value_parser!(OsString))
                .help("same as -x, but allow setting the start value"),
        )
        .arg(
            Arg::new(FILTER)
                .long(FILTER)
                .value_name("COMMAND")
                .action(ArgAction::Set)
                .num_args(1)
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString))
                .help("write to shell COMMAND; file name is $FILE"),
        )
        .arg(
            Arg::new(VERBOSE)
                .long(VERBOSE)
                .action(ArgAction::SetTrue)
                .help("print a diagnostic just before each output file is opened"),
        )
        .arg(
            Arg::new(SEPARATOR)
                .short('t')
                .long(SEPARATOR)
                .value_name("SEP")
                .action(ArgAction::Set)
                .num_args(1)
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString))
                .help(
                    "use SEP instead of newline as the record separator;\n\n     '\\0' (zero) specifies the NUL character",
                ),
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
        .after_help(AFTER_HELP);

    // glibc's optstring lists the ten digits, so `-22` and the `-300` of `-x300e` are
    // options and never operands; `scan` reads their value (upstream rewrites them out of
    // the arguments instead, which is why its tests need `handle_obsolete`).
    for (i, d) in DIGITS.iter().enumerate() {
        cmd = cmd.arg(
            Arg::new(DIGIT_IDS[i])
                .short(*d)
                .action(ArgAction::SetTrue)
                .hide(true),
        );
    }
    cmd
}
const AFTER_HELP: &str = "\n\
Output pieces of FILE to PREFIXaa, PREFIXab, ...;\n\
default size is 1000 lines, and default PREFIX is 'x'.\n\
\n\
With no FILE, or when FILE is -, read standard input.\n\
\n\
SIZE may be a number with an optional multiplier suffix: b 512, k 1024, K 1024,\n\
m 1024*1024, M 1024*1024, G 1024*1024*1024, and so on up to T, P, E, Z, Y, R, Q;\n\
an optional second suffix B or D means powers of 1000 (kB 1000, KB 1000) and iB the\n\
powers of 1024 (KiB 1024).\n\
\n\
CHUNKS may be:\n\
  N       split into N files based on size of input\n\
  K/N     output Kth of N to stdout\n\
  l/N     split into N files without splitting lines/records\n\
  l/K/N   output Kth of N to stdout without splitting lines/records\n\
  r/N     like 'l' but use round robin distribution\n\
  r/K/N   likewise but only output Kth of N to stdout\n\
\n\
-N (obsolete) means the same as -l N; its digits may sit in one cluster with other\n\
short options, as in `split -x300e FILE`. A second way of splitting is an error.\n";

/// The text of `split --help` (stdout, exit 0).
pub fn help_text() -> String {
    let mut t = command().render_help().to_string();
    if !t.ends_with("\n") {
        t.push('\n');
    }
    t
}

/// The text of `split --version`.
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Split as gvnix_applet_api::AppletImpl>::META)
}

// -----------------------------------------------------------------------------
// The option loop, replayed over the arguments
// -----------------------------------------------------------------------------

const DIGIT_IDS: [&str; 10] = [
    "digit-0", "digit-1", "digit-2", "digit-3", "digit-4", "digit-5", "digit-6", "digit-7",
    "digit-8", "digit-9",
];
const DIGITS: [char; 10] = ['0', '1', '2', '3', '4', '5', '6', '7', '8', '9'];

/// The two shapes of a GNU argument-loop failure (08 §2: match both).
enum Stop {
    /// `error (0, 0, …)` then `usage (EXIT_FAILURE)`: the message, then the `Try 'split
    /// --help' for more information.` line, exit 1.
    Usage(String),
    /// `error (EXIT_FAILURE, …)`: one message, exit 1, and no `Try` line.
    Refused(String),
}

/// GNU's `enum Split_type` value (`split.c:128-131`), as the loop keeps it.
const T_UNDEF: u8 = 0;
const T_BYTES: u8 = 1;
const T_BYTESLINES: u8 = 2;
const T_LINES: u8 = 3;
const T_DIGITS: u8 = 4;
const T_CHUNK_BYTES: u8 = 5;
const T_CHUNK_LINES: u8 = 6;
const T_RR: u8 = 7;

/// `IDX_MAX` in `xdectoimax (optarg, 0, IDX_MAX, …)` (`split.c:1397`): `intmax_t`.
const IDX_MAX: i128 = 9223372036854775807;

/// What the loop keeps (`split.c:1364-1520`).
struct Scan {
    split_type: u8,
    n_units: u64,
    k_units: u64,
    /// `suffix_alphabet` (`split.c:1545-1553`).
    alphabet: SuffixAlphabet,
    /// `suffix_length` as `-a` sets it; 0 means not set (`split.c:174`: `if (suffix_length)`).
    suffix_length: usize,
    /// `numeric_suffix_start`, with GNU's leading zeros removed. `Some("")` is the
    /// reference's reading of `--numeric-suffixes=`: widening off, starting at `x00`.
    suffix_start: Option<String>,
    additional: Option<OsString>,
    elide: bool,
    unbuffered: bool,
    verbose: bool,
    /// `eolchar`, `-1` until a `-t` sets it (`split.c:116`).
    eol: i32,
    display: Option<Display>,
    operands: Vec<OsString>,
    stopped: Option<Stop>,
    /// `digits_optind` (`split.c:1443-1450`): the `this_optind` of the last digit option
    /// read, 0 meaning none. A digit read with a different one restarts the number: that
    /// is what separates one number from another, and it is glibc's argv index rather than
    /// ours, because glibc permutes argv (`split.c:1376`, `1500-1502`).
    digits_optind: usize,
}

fn new_scan() -> Scan {
    Scan {
        split_type: T_UNDEF,
        n_units: 0,
        k_units: 0,
        alphabet: SuffixAlphabet::Alphabetic,
        suffix_length: 0,
        suffix_start: None,
        additional: None,
        elide: false,
        unbuffered: false,
        verbose: false,
        eol: -1,
        display: None,
        operands: Vec::new(),
        stopped: None,
        digits_optind: 0,
    }
}

// The getopt model of `command()`: a pure function of it, built once per process (04 §7
// forbids `static mut` and mutable global state, not a memo of an immutable value).
fn opt_table() -> &'static OptTable {
    static TABLE: std::sync::OnceLock<OptTable> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| OptTable::new(&command()))
}

/// True when the bytes of `b` start with `p`.
fn starts_with(b: &[u8], p: &[u8]) -> bool {
    b.len() >= p.len() && &b[..p.len()] == p
}

/// C `isspace`, as gnulib's parsers use it.
fn is_c_space(c: u8) -> bool {
    c == 0x20 || c == 0x09 || c == 0x0a || c == 0x0b || c == 0x0c || c == 0x0d
}

/// `skip any whitespace` (`split.c:1425-1426`), and the same in `strtoumax`.
fn skip_space(b: &[u8]) -> &[u8] {
    let mut i = 0;
    while i < b.len() && is_c_space(b[i]) {
        i += 1;
    }
    &b[i..]
}

/// GNU's `quote (optarg)`: the locale's quoting of the argument's own bytes.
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

/// Replays the reference's option loop over the arguments, in glibc's order: the messages
/// and the exit status are `split.c`'s, not clap's (see the note above `command`). Long
/// names are resolved with the core's own getopt model, which is what makes an
/// abbreviation behave as `getopt_long` does (04 §2).
fn scan(args: &[OsString]) -> Scan {
    let table = opt_table();
    let mut s = new_scan();
    let mut i = 0;
    // glibc's `optind` (`split.c`'s `this_optind`, 1376): the index of the argv element the
    // next option would be read from, in glibc's numbering (1 = args[0]). It does not move
    // past an operand: glibc permutes argv, so the option after an operand is *found* later
    // but read with the operand's index, which is the one thing that distinguishes two
    // numbers written in one argument (`split in -12` is not `-l 12`: the digits are read as
    // `1` at index 1 and `2` at index 2, and the second group wins). Measured against glibc
    // with the loop of `split.c:1373-1505` printed; see the unit tests.
    let mut optind = 1usize;
    while i < args.len() {
        let a = &args[i];
        i += 1;
        // This argument's 1-based index: glibc's, since args[0] is argv[1].
        let p = i;
        let b = a.as_encoded_bytes();
        // glibc's own wording quotes the argument as typed.
        let tok = String::from_utf8_lossy(b); // lint: allow(lossy) glibc messages
        if b == b"--" {
            // glibc's end of options: everything after it is an operand. Measured:
            // `split -- -2 in` reads the file named `-2`.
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
                (ValueKind::Required | ValueKind::Optional, Some(v)) => {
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
                // glibc's `optional_argument` takes a value only when it is attached:
                // `--numeric-suffixes 5` leaves `5` an operand (measured).
                (ValueKind::Optional, None) => {
                    if !apply_long(&mut s, &full, None) {
                        return s;
                    }
                }
            }
            // glibc has read this argument (and a value taken from the next one): its index
            // moves past what was consumed, which is what makes the digits of a later `-12`
            // one number again (`in --additional-suffix=.txt -12` is `-l 12`).
            optind = i + 1;
            continue;
        }
        let Some(cluster) = b.strip_prefix(b"-").filter(|c| !c.is_empty()) else {
            // an operand: glibc's getopt permutes them to the end (`split.c`'s optstring
            // has no `+`), so `split in -l 2` still reads `-l 2`. `optind` stays: an option
            // found after an operand is read with the operand's index.
            s.operands.push(a.clone());
            continue;
        };
        let mut k = 0;
        // Digits in one argument are one number only while glibc reads them from one index.
        // It reads the first character of a permuted argument at the index it had to search
        // from, and the rest of that argument at the argument's own index (`split.c:1376`,
        // `1500-1502`), so after an operand `split in -12` is `-l 2` and not `-l 12`.
        let first_optind = optind;
        while k < cluster.len() {
            let c = cluster[k] as char;
            let this_optind = if k == 0 { first_optind } else { p };
            if c.is_ascii_digit() {
                // `case '0'`…`'9'`: the obsolete `-l` spelling, an option of GNU's optstring
                // and never an operand (`split -22 in` is `-l 22`).
                if !apply_digit(&mut s, this_optind, cluster[k]) {
                    return s;
                }
                k += 1;
                continue;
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
                    // glibc's optstring gives no short option of `split` an optional
                    // argument, so `-d5` is `-d` followed by the digit option `5`
                    // (measured: numeric suffixes, five lines per file).
                    if !apply_short(&mut s, c, None) {
                        return s;
                    }
                    k += 1;
                }
            }
        }
        // glibc has read to the end of this argument (and of a value taken from the next
        // one, which `i` counted), so its index moves past what was consumed.
        optind = i + 1;
    }
    s
}

/// `case '0'`…`'9'` (`split.c:1437-1454`): the obsolete `-l` spelling. `d` is the digit
/// byte, as glibc read it.
fn apply_digit(s: &mut Scan, this_optind: usize, d: u8) -> bool {
    if s.split_type == T_UNDEF {
        s.split_type = T_DIGITS;
        s.n_units = 0;
    } else if s.split_type != T_DIGITS {
        return one_way(s);
    }
    // `if (digits_optind != 0 && digits_optind != this_optind) n_units = 0;`: digits read
    // at another index are another number, and the last one wins (measured: `split -3 -4 in`
    // is `-l 4`, `split in -12` is `-l 2`, `split in -3 -12` is `-l 12`).
    if s.digits_optind != 0 && s.digits_optind != this_optind {
        s.n_units = 0;
    }
    s.digits_optind = this_optind;
    // `ckd_mul`/`ckd_add` saturate at `INTMAX_MAX` (`split.c:1451-1453`).
    let v: u64 = u64::from(d - b'0');
    s.n_units = s.n_units.saturating_mul(10).saturating_add(v);
    true
}

/// `FAIL_ONLY_ONE_WAY()` (`split.c:1409-1435`): a second way of splitting. Ends the loop.
fn one_way(s: &mut Scan) -> bool {
    s.stopped = Some(Stop::Usage("cannot split in more than one way".to_string()));
    false
}

/// A short option, at its position in the loop (`split.c:1381-1520`).
fn apply_short(s: &mut Scan, c: char, value: Option<&[u8]>) -> bool {
    match c {
        'b' => set_strategy(s, T_BYTES, "invalid number of bytes", value, true),
        'l' => set_strategy(s, T_LINES, "invalid number of lines", value, false),
        'C' => set_strategy(s, T_BYTESLINES, "invalid number of lines", value, true),
        'n' => set_number(s, value),
        'a' => set_suffix_length(s, value),
        'd' => set_suffix_type(s, SuffixAlphabet::Numeric, None),
        'x' => set_suffix_type(s, SuffixAlphabet::Hex, None),
        'e' => {
            s.elide = true;
            true
        }
        'u' => {
            s.unbuffered = true;
            true
        }
        't' => set_separator(s, value.unwrap_or_default()),
        _ => true,
    }
}

/// A long option, by the full name the core's model resolved it to.
fn apply_long(s: &mut Scan, name: &str, value: Option<&[u8]>) -> bool {
    use options::*;
    match name {
        BYTES => set_strategy(s, T_BYTES, "invalid number of bytes", value, true),
        LINES => set_strategy(s, T_LINES, "invalid number of lines", value, false),
        LINE_BYTES => set_strategy(s, T_BYTESLINES, "invalid number of lines", value, true),
        NUMBER => set_number(s, value),
        ELIDE => {
            s.elide = true;
            true
        }
        UNBUFFERED => {
            s.unbuffered = true;
            true
        }
        SUFFIX_LENGTH => set_suffix_length(s, value),
        ADDITIONAL_SUFFIX => set_additional_suffix(s, value),
        NUMERIC_SUFFIXES => set_suffix_type(s, SuffixAlphabet::Numeric, value),
        HEX_SUFFIXES => set_suffix_type(s, SuffixAlphabet::Hex, value),
        VERBOSE => {
            s.verbose = true;
            true
        }
        SEPARATOR => set_separator(s, value.unwrap_or_default()),
        FILTER => {
            // Spec card §3: `--filter` is the Exec action, post-pilot: listed in `--help`,
            // refused here (08 §2).
            s.stopped = Some(Stop::Usage(UsageError::unsupported("--filter").message));
            false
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

/// `case 'b'`/`'l'`/`'C'`: the one-way check comes before the value (`split.c:1408-1435`),
/// which is why `-b x -l 2` reports the bytes error while `-l 2 -b x` reports the conflict.
/// `sizes` selects GNU's multiplier set (`"bEGKkMmPQRTYZ0"` for `-b`/`-C`, empty for `-l`);
/// `msgid` is the reference's, which `-C` shares with `-l` (`split.c:1417`).
fn set_strategy(s: &mut Scan, stype: u8, msgid: &str, value: Option<&[u8]>, sizes: bool) -> bool {
    if s.split_type != T_UNDEF {
        return one_way(s);
    }
    let v = value.unwrap_or_default();
    match parse_units(v, sizes) {
        Some(n) => {
            s.split_type = stype;
            s.n_units = n;
            true
        }
        None => {
            s.stopped = Some(Stop::Refused(format!(
                "{m}: {q}",
                m = msgid,
                q = gnu_quote(v)
            )));
            false
        }
    }
}

/// `parse_n_units` (`split.c:1246-1256`): a decimal number with the option's multiplier
/// set, at least 1. Above the reference's maximum the value is accepted and clamped
/// (`OVERFLOW_OK`, `split.c:1243`): measured, `split -b 99999999999999999999999999 in`
/// writes the input into one file.
fn parse_units(value: &[u8], sizes: bool) -> Option<u64> {
    let text = std::str::from_utf8(value).unwrap_or("");
    let suffixes: &str = if sizes { gnu::SIZE_SUFFIXES_HEAD } else { "" };
    match gnu::parse_gnu_size_with(text, suffixes) {
        Ok(n) => {
            if n > 0 {
                Some(n)
            } else {
                None
            }
        }
        Err(GnuParseError::Overflow) => Some(u64::MAX),
        Err(_) => None,
    }
}

/// `case 'n'`: skip any whitespace, read the `l/` and `r/` prefixes (`split.c:1424-1428`),
/// then `parse_chunk`.
fn set_number(s: &mut Scan, value: Option<&[u8]>) -> bool {
    if s.split_type != T_UNDEF {
        return one_way(s);
    }
    let v = skip_space(value.unwrap_or_default());
    let stype: u8;
    let rest: &[u8];
    if starts_with(v, b"r/") {
        stype = T_RR;
        rest = &v[2..];
    } else if starts_with(v, b"l/") {
        stype = T_CHUNK_LINES;
        rest = &v[2..];
    } else {
        stype = T_CHUNK_BYTES;
        rest = v;
    }
    match parse_chunk(rest) {
        Some((k, n)) => {
            s.split_type = stype;
            s.k_units = k;
            s.n_units = n;
            true
        }
        None => {
            s.stopped = Some(Stop::Refused(chunk_error(rest)));
            false
        }
    }
}

/// `parse_chunk` (`split.c:1265-1288`): `N`, or `K/N` when a number is immediately
/// followed by `/`. A remainder that is not a positive integer, and an argument that is
/// not a number, are `invalid number of chunks: ‘<what the reference quotes>’`; a K
/// outside `1…N` is `invalid chunk number: ‘<K as written>’`. All of them are
/// `error (EXIT_FAILURE, …)`: one message, exit 1, no `Try` line. Measured with
/// `cargo xtask gnu-run split -- -n <arg>`: `1k` is refused (no multipliers here),
/// `1/2/3` names the remainder `2/3`, `5/` names the empty string, `0/5` names `0`,
/// `"5 /2"` names the whole argument, and `+5` is accepted.
fn parse_chunk(arg: &[u8]) -> Option<(u64, u64)> {
    match unsigned_int(arg) {
        Some((n, rest)) => {
            if starts_with(rest, b"/") {
                let tail: &[u8] = &rest[1..];
                match unsigned_int(tail) {
                    Some((n2, rest2)) => {
                        // The denominator must be a positive number, and `K` must be
                        // one of `1…N`; either failure is the reference's, and `chunk_error`
                        // decides which of its two messages it is (`split.c:1252-1332`).
                        if n2 > 0 && rest2.is_empty() && n >= 1 && n <= n2 {
                            return Some((n, n2));
                        }
                        return None;
                    }
                    None => return None,
                }
            }
            if n > 0 && rest.is_empty() {
                return Some((0, n));
            }
            None
        }
        None => None,
    }
}

/// GNU's message for the rejection above, quoting exactly the part `split.c` quotes
/// (`quote_mem (arg, argend - arg)` for the chunk number, the whole argument otherwise).
fn chunk_error(arg: &[u8]) -> String {
    // The part that failed to parse is the part the reference quotes (`split.c:1252-1332`,
    // measured with `cargo xtask gnu-run`): `-n x/2` quotes `x/2`, `-n 1/x` quotes `x`,
    // `-n 2/3/4` quotes `3/4`, `-n 1/` quotes the empty string, and a valid `K/N` pair
    // with `K` outside `1…N` quotes `K`.
    match unsigned_int(arg) {
        None => {
            format!("invalid number of chunks: {q}", q = gnu_quote(arg))
        }
        Some((k, rest)) => {
            if starts_with(rest, b"/") {
                let tail: &[u8] = &rest[1..];
                match unsigned_int(tail) {
                    None => return format!("invalid number of chunks: {q}", q = gnu_quote(tail)),
                    Some((n, rest2)) => {
                        if !rest2.is_empty() || n == 0 {
                            return format!("invalid number of chunks: {q}", q = gnu_quote(tail));
                        }
                        if k == 0 || k > n {
                            let ktext: &[u8] = &arg[..(arg.len() - rest.len())];
                            return format!("invalid chunk number: {q}", q = gnu_quote(ktext));
                        }
                        return format!("invalid number of chunks: {q}", q = gnu_quote(arg));
                    }
                }
            }
            // No `/`: the whole argument must be a number of at least 1.
            format!("invalid number of chunks: {q}", q = gnu_quote(arg))
        }
    }
}

/// What the reference's number readers answered: a value, no value, or one too large
/// (`lib/optexts.c`'s `xstrtoimax`/`xdectoimax` return codes, which `split.c` turns into
/// its three numeric diagnostics).
enum Xi {
    Value(i128),
    Bad,
    TooBig,
}

/// The leading decimal number of `b`, as `xstrtoimax (…, 10, …)` reads it: optional
/// spaces, an optional `+`, digits, and the rest of the argument as a separate value so
/// the caller can look for its `/`. No digits at all, or an overflow past the range of
/// the count, is `None`; the reference clamps an overflow to the maximum, and no count
/// that large can be reached, so the clamp is what the caller sees.
fn unsigned_int(b: &[u8]) -> Option<(u64, &[u8])> {
    let s = skip_space(b);
    let mut i = 0;
    if !s.is_empty() && s[0] == b'+' {
        i = 1;
    }
    let start = i;
    let mut v: u64 = 0;
    let mut over = false;
    while i < s.len() {
        let c = s[i];
        if !c.is_ascii_digit() {
            break;
        }
        let d: u64 = u64::from(c - b'0');
        match v.checked_mul(10).and_then(|x| x.checked_add(d)) {
            Some(x) => v = x,
            None => over = true,
        }
        i += 1;
    }
    if i == start {
        return None;
    }
    if over {
        v = u64::MAX
    }
    Some((v, &s[i..]))
}

/// `xstrtoimax (arg, NULL, 10, &n, "")`: whitespace, one sign, decimal digits, and nothing
/// after them.
fn xint(b: &[u8]) -> Xi {
    let s = skip_space(b);
    if s.is_empty() {
        return Xi::Bad;
    }
    let mut i = 0;
    let mut neg = false;
    if s[0] == b'+' {
        i = 1;
    } else if s[0] == b'-' {
        neg = true;
        i = 1;
    }
    let start = i;
    let mut v: i128 = 0;
    let mut over = false;
    while i < s.len() {
        let c = s[i];
        if !c.is_ascii_digit() {
            break;
        }
        // Once past the range there is nothing to add: glibc's `strtoumax` saturates at
        // its type's max and sets ERANGE, which is the `TooBig` answer below. Keeping the
        // loop going only checks that nothing but digits follows, which distinguishes
        // `TooBig` from `Bad`.
        if !over {
            v = v * 10 + i128::from(c - b'0');
            if v > IDX_MAX {
                over = true;
            }
        }
        i += 1;
    }
    if i == start || i != s.len() {
        return Xi::Bad;
    }
    if over {
        return Xi::TooBig;
    }
    Xi::Value(if neg { -v } else { v })
}

/// `-a N`: `xdectoimax (optarg, 0, IDX_MAX, "", _("invalid suffix length"), 0)`
/// (`split.c:1396-1399`). Measured with `cargo xtask gnu-run`: `-a x` names no errno,
/// `-a -1` is `Numerical result out of range`, a value beyond `intmax_t` is `Value
/// too large for defined data type`, and `-a +5`, `-a ' 5'`, `-a -0` are accepted.
fn set_suffix_length(s: &mut Scan, value: Option<&[u8]>) -> bool {
    let v = value.unwrap_or_default();
    match xint(v) {
        Xi::Value(n) => {
            if (0..=IDX_MAX).contains(&n) {
                // `-a 0` is the reference's own "no explicit length" state
                // (`set_suffix_length`, `split.c:166-174`), as is no `-a` at all.
                if n > 0 {
                    s.suffix_length = n as usize;
                }
                return true;
            }
            s.stopped = Some(Stop::Refused(format!(
                "invalid suffix length: {q}: Numerical result out of range",
                q = gnu_quote(v)
            )));
            false
        }
        Xi::TooBig => {
            s.stopped = Some(Stop::Refused(format!(
                "invalid suffix length: {q}: Value too large for defined data type",
                q = gnu_quote(v)
            )));
            false
        }
        Xi::Bad => {
            s.stopped = Some(Stop::Refused(format!(
                "invalid suffix length: {q}",
                q = gnu_quote(v)
            )));
            false
        }
    }
}

/// `-d`, `-x`, `--numeric-suffixes[=FROM]`, `--hex-suffixes[=FROM]` (`split.c:1544-1556`):
/// the option sets the alphabet first, and only then is a value given to it checked
/// against that alphabet (`strlen (optarg) != strspn (optarg, suffix_alphabet)`), with
/// GNU's `%s: invalid start value for {numerical,hexadecimal} suffix` followed by
/// `usage (EXIT_FAILURE)` — so this one does carry the `Try` line. Leading zeros are then
/// dropped, keeping one when that is all there is (`split.c:1481-1485`).
fn set_suffix_type(s: &mut Scan, alphabet: SuffixAlphabet, value: Option<&[u8]>) -> bool {
    s.alphabet = alphabet;
    let v: &[u8] = value.unwrap_or_default();
    let chars: &[u8] = match alphabet {
        SuffixAlphabet::Numeric => b"0123456789",
        SuffixAlphabet::Hex => b"0123456789abcdef",
        SuffixAlphabet::Alphabetic => b"abcdefghijklmnopqrstuvwxyz",
    };
    let mut bad = false;
    for c in v {
        if !contains_byte(chars, *c) {
            bad = true;
        }
    }
    if bad {
        let what: &str = match alphabet {
            SuffixAlphabet::Hex => "invalid start value for hexadecimal suffix",
            _ => "invalid start value for numerical suffix",
        };
        s.stopped = Some(Stop::Usage(format!("{q}: {w}", q = gnu_quote(v), w = what)));
        return false;
    }
    // A start value exists only when the option carried one: plain `-d`, `-x` and
    // `--numeric-suffixes` keep the default start and the automatic length, while
    // `--numeric-suffixes=` (an empty value) is the reference's widening-off case that
    // starts at `x00` (`split.c:1481-1489` reads `optarg` only when there is one).
    match &value {
        None => {}
        Some(t0) => {
            let mut t: &[u8] = t0;
            while t.len() > 1 && t[0] == b'0' {
                t = &t[1..];
            }
            s.suffix_start = Some(String::from_utf8_lossy(t).into_owned()); // lint: allow(lossy) digits only
        }
    }
    true
}

/// True when `c` is one of the bytes of `chars`.
fn contains_byte(chars: &[u8], c: u8) -> bool {
    for x in chars {
        if *x == c {
            return true;
        }
    }
    false
}

/// `-t SEP` (`split.c:1466-1483`): one byte; the two-character sequence `\0` means NUL;
/// an empty argument is `empty record separator`, a longer one is
/// `multi-character separator ‘…’`, and a second, different separator is
/// `multiple separator characters specified`. All of them are `error (EXIT_FAILURE, …)`:
/// one message, exit 1, no `Try` line. Repeating the same separator is fine (measured).
fn set_separator(s: &mut Scan, value: &[u8]) -> bool {
    if value.is_empty() {
        s.stopped = Some(Stop::Refused("empty record separator".to_string()));
        return false;
    }
    let mut neweol: i32 = i32::from(value[0]);
    if value.len() > 1 {
        if value.len() == 2 && value[0] == b'\\' && value[1] == b'0' {
            neweol = 0;
        } else {
            s.stopped = Some(Stop::Refused(format!(
                "multi-character separator {q}",
                q = gnu_quote(value)
            )));
            return false;
        }
    }
    if s.eol >= 0 && s.eol != neweol {
        s.stopped = Some(Stop::Refused(
            "multiple separator characters specified".to_string(),
        ));
        return false;
    }
    s.eol = neweol;
    true
}

/// `--additional-suffix=SUFFIX` (`split.c:1383-1395`): a name that is not a single
/// component, or that ends in a separator, is answered with `error (0, 0, …)` plus
/// `usage (EXIT_FAILURE)`, so this one carries the `Try` line too.
fn set_additional_suffix(s: &mut Scan, value: Option<&[u8]>) -> bool {
    let v: &[u8] = value.unwrap_or_default();
    if contains_byte(v, b'/') {
        s.stopped = Some(Stop::Usage(format!(
            "invalid suffix {q}, contains directory separator",
            q = gnu_quote(v)
        )));
        return false;
    }
    s.additional = Some(crate::platform::os_from_bytes(v));
    true
}

/// `set_suffix_length` (`split.c:166-208`) plus the alphabet and the start value the loop
/// collected: exactly the parameters of the core's `gnu::SuffixGen`.
///
/// * With `-n`, GNU pre-computes the width that can number the files and switches
///   automatic widening off; a user `-a` smaller than that is
///   `the suffix length needs to be at least N` (`error (EXIT_FAILURE, …)`: one message,
///   exit 1, no `Try` line — measured for `-a 1 -n 27`, `-d -a 1 -n 101` and
///   `--numeric-suffixes=5 -a 1 -n 96`).
/// * A start value switches widening off on its own, and joins the pre-computed width only
///   when it is below the number of chunks (`split.c:175-186`).
fn suffix_spec(s: &Scan) -> Result<SuffixSpec, String> {
    let chunks: Option<u64> =
        if s.split_type == T_CHUNK_BYTES || s.split_type == T_CHUNK_LINES || s.split_type == T_RR {
            Some(s.n_units)
        } else {
            None
        };
    let needed: usize = if let Some(n) = chunks {
        let add: u64 = if let Some(v) = start_value(s) {
            if v < n { v } else { 0 }
        } else {
            0
        };
        SuffixGen::required_length(s.alphabet, n.saturating_add(add), 0)
    } else {
        0
    };
    let length: Option<usize> = if s.suffix_length > 0 {
        if needed > s.suffix_length {
            return Err(
                format!("the suffix length needs to be at least {n}", n = needed).to_string(),
            );
        }
        Some(s.suffix_length)
    } else if chunks.is_some() || s.suffix_start.is_some() {
        Some(needed.max(2))
    } else {
        None
    };
    // An empty start value is the reference's `x00` with widening off, which is the fixed
    // length above with no start value at all.
    let start: Option<String> = if s.suffix_start == Some("".to_string()) {
        None
    } else {
        s.suffix_start.clone()
    };
    Ok(SuffixSpec {
        alphabet: s.alphabet,
        length,
        start,
        start_value: start_value(s),
        additional: s.additional.clone(),
    })
}

/// The start value as a decimal integer, as `xstrtoimax (…, 10, …)` reads it.
fn start_value(s: &Scan) -> Option<u64> {
    if let Some(t) = &s.suffix_start
        && let Some((v, rest)) = unsigned_int(t.as_bytes())
        && rest.is_empty()
    {
        return Some(v);
    }
    None
}

/// The strategy the loop settled on, in the shape `run` reads (spec card §2).
fn resolve(s: &Scan) -> (Strat, NumberType) {
    if s.split_type == T_BYTES {
        return (Strat::Bytes, NumberType::Chunks);
    }
    if s.split_type == T_BYTESLINES {
        return (Strat::LineBytes, NumberType::Chunks);
    }
    if s.split_type == T_LINES || s.split_type == T_DIGITS {
        return (Strat::Lines, NumberType::Chunks);
    }
    let number: NumberType = if s.split_type == T_CHUNK_BYTES {
        if s.k_units > 0 {
            NumberType::KthChunks
        } else {
            NumberType::Chunks
        }
    } else if s.split_type == T_CHUNK_LINES {
        if s.k_units > 0 {
            NumberType::KthLineChunks
        } else {
            NumberType::LineChunks
        }
    } else if s.k_units > 0 {
        NumberType::KthRoundRobin
    } else {
        NumberType::RoundRobin
    };
    (Strat::Number, number)
}

/// The arguments of a `--help`/`--version` run: glibc exits from inside the option loop,
/// so nothing else is checked and no file is read.
fn with_display(d: Display) -> SplitArgs {
    SplitArgs {
        strat: Strat::Lines,
        number: NumberType::Chunks,
        n_units: 1000,
        k_units: 0,
        suffix: SuffixSpec {
            alphabet: SuffixAlphabet::Alphabetic,
            length: None,
            start: None,
            start_value: None,
            additional: None,
        },
        input: OsString::from("-"),
        prefix: OsString::from("x"),
        elide: false,
        eol: 10,
        verbose: false,
        unbuffered: false,
        display: Some(d),
    }
}

/// `split.c`'s answer to the arguments: the option loop above, then the defaults, the
/// suffix calculation, the operands, and the start-value check, in the reference's order
/// (`split.c:1490-1528`).
pub fn parse(m: &clap::ArgMatches, c: &ParseCtx) -> Result<SplitArgs, UsageError> {
    let _ = m; // the values come from the replay above; see the note at the top of this file
    let mut s = scan(&c.args);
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
    // The default strategy: 1000 lines (`split.c:1494-1498`).
    if s.split_type == T_UNDEF {
        s.split_type = T_LINES;
        s.n_units = 1000;
    }
    // A zero count is only reachable here through the obsolete `-0`; `-l 0`, `-b 0` and
    // `-C 0` were refused at their own position. GNU answers with the `Try` line
    // (`split.c:1500-1503`, measured: `split: invalid number of lines: ‘0’`).
    if s.n_units == 0 {
        return Err(UsageError::new(
            format!("invalid number of lines: {q}", q = quote_arg("0")).to_string(),
        ));
    }
    // The default record separator (`split.c:1504-1506`).
    if s.eol < 0 {
        s.eol = 10;
    }
    let suffix = match suffix_spec(&s) {
        Ok(x) => x,
        Err(msg) => {
            return Err(UsageError::fatal(msg, 1));
        }
    };
    // The operands (`split.c:1508-1520`): INPUT then PREFIX; a third operand is
    // `extra operand ‘…’` with the `Try` line (measured).
    let (strat, number) = resolve(&s);
    if s.operands.len() > 2 {
        return Err(UsageError::new(
            format!(
                "extra operand {q}",
                q = quote_name(s.operands[2].as_os_str(), QuoteStyle::Locale)
            )
            .to_string(),
        ));
    }
    // The start value must fit the length; this check comes after the operand check
    // (split.c:1522-1528).
    // (`split.c:1522-1528`, measured with `cargo xtask gnu-run split -- -a 1
    // --numeric-suffixes=12 x`).
    if let Some(st) = &suffix.start {
        // The default width of a numeric or hexadecimal suffix is two characters
        // (`SuffixGen::new`, which is what the generator is built with).
        let len: usize = suffix.length.unwrap_or(2);
        if st.len() > len {
            return Err(UsageError::new(
                "numerical suffix start value is too large for the suffix length".to_string(),
            ));
        }
    }
    let input: OsString = if !s.operands.is_empty() {
        s.operands[0].clone()
    } else {
        OsString::from("-")
    };
    let prefix: OsString = if s.operands.len() > 1 {
        s.operands[1].clone()
    } else {
        OsString::from("x")
    };
    Ok(SplitArgs {
        strat,
        number,
        n_units: s.n_units,
        k_units: s.k_units,
        suffix,
        input,
        prefix,
        elide: s.elide,
        eol: s.eol as u8,
        verbose: s.verbose,
        unbuffered: s.unbuffered,
        display: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the core does with the arguments: its glibc model first, then clap, then
    /// `parse` with the raw arguments in `ParseCtx` (04 §2, api-0.3).
    pub fn parsed(argv: &[&str]) -> Result<SplitArgs, UsageError> {
        let cmd = command();
        let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
        // The core owns this report: `<prog>: <glibc's message>`, the `Try` line, and
        // the applet's usage status (04 §2, api-0.3) — which is what the recorded
        // `split-err-usage` golden shows.
        if let Err(e) = OptTable::new(&cmd).validate(&raw) {
            return Err(UsageError::new(e.to_string()));
        }
        match cmd.try_get_matches_from(std::iter::once("split").chain(argv.iter().copied())) {
            // A clap failure means the core's model of glibc and clap disagreed; the
            // message below is the one the stage prints, with the `Try` line and the
            // usage status (04 §2).
            Err(e) => Err(UsageError::new(e.to_string())),
            Ok(m) => {
                let ctx = ParseCtx {
                    prog: "split".into(),
                    args: raw,
                    ..ParseCtx::default()
                };
                parse(&m, &ctx)
            }
        }
    }

    /// A run whose arguments are accepted.
    pub fn a(argv: &[&str]) -> SplitArgs {
        parsed(argv).expect("parse")
    }

    /// The usage error of a run whose arguments are rejected, exactly as the reference
    /// words it: `<message>` and, when the reference printed one, the `Try` line.
    fn err(argv: &[&str]) -> String {
        match parsed(argv) {
            Ok(_) => "".to_string(),
            Err(e) => {
                let mut m = e.message;
                if e.hint {
                    m += "\nTry 'split --help' for more information.";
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

    /// The spec card §7: `split` is a 1000-line cutter of the stage input, writing `x`
    /// plus two alphabetic characters. Every other answer is a deviation from this.
    #[test]
    fn defaults_are_a_thousand_lines_of_the_stage_input() {
        let x = a(&[]);
        assert_eq!(x.strat, Strat::Lines);
        assert_eq!(x.n_units, 1000);
        assert_eq!(x.k_units, 0);
        assert_eq!(x.input, OsString::from("-"));
        assert_eq!(x.prefix, OsString::from("x"));
        assert_eq!(x.eol, 0x0a);
        assert_eq!(x.suffix.alphabet, SuffixAlphabet::Alphabetic);
        assert_eq!(x.suffix.length, None);
        assert_eq!(x.suffix.start, None);
        assert_eq!(x.suffix.additional, None);
        assert!(!x.verbose && !x.elide && !x.unbuffered);
        assert_eq!(x.display, None);
    }

    /// `-l NUMBER`, `--lines=NUMBER`, and the obsolete `-NUMBER` (`split.c:1385-1387`,
    /// 1418-1428, 1443-1450): all three set `n_units`.
    #[test]
    fn lines_per_file_comes_from_the_three_spellings() {
        assert_eq!(a(&["-l", "2"]).n_units, 2);
        assert_eq!(a(&["--lines=5"]).n_units, 5);
        assert_eq!(a(&["-22"]).n_units, 22);
        assert_eq!(a(&["-22"]).strat, Strat::Lines);
        // a later argument restarts the digit count (`split.c:1443-1450`): `-2 -3` is 3
        assert_eq!(a(&["-2", "-3"]).n_units, 3);
        // …while one argument's digits are one number: `-22` is 22, not 2 and 2
        assert_eq!(a(&["-0", "-9"]).n_units, 9);
    }

    /// The digits of the obsolete `-N` are read at glibc's argv index, not at ours:
    /// `this_optind` is the argument glibc's getopt had to *search from* once it permutes
    /// argv (`split.c:1376`, `1500-1502`), so an operand between two numbers changes where
    /// one number stops and the next starts. Measured on 9.4 (the pieces it wrote for a
    /// 30-line input), and against glibc with the loop of `split.c:1373-1505` printed, which
    /// is what shows the `this_optind` of every digit.
    #[test]
    fn digits_after_an_operand_are_restarted_by_glibcs_index() {
        // Nothing before the digits: one argument's digits are one number, in one cluster or
        // spread over other short options in it.
        assert_eq!(a(&["-12", "in"]).n_units, 12);
        assert_eq!(a(&["-1e2", "in"]).n_units, 12);
        // An operand first: glibc reads the first digit at the operand's index and the rest
        // of the same argument at its own, so the first is a number of its own and loses.
        assert_eq!(a(&["in", "-12"]).n_units, 2);
        assert_eq!(a(&["in", "-123"]).n_units, 23);
        assert_eq!(a(&["in", "-1e2"]).n_units, 2);
        // The last group wins, at whichever index it was read at.
        assert_eq!(a(&["in", "-1", "-2"]).n_units, 2);
        assert_eq!(a(&["in", "-12", "-3"]).n_units, 3);
        assert_eq!(a(&["in", "-3", "-12"]).n_units, 12);
        assert_eq!(a(&["-12", "in", "-3"]).n_units, 3);
        // An option between the operand and the digits moves glibc's index past it, and the
        // digits are one argument's number again — the operand no longer separates them.
        assert_eq!(a(&["-d", "in", "-12"]).n_units, 2);
        assert_eq!(a(&["in", "-d", "-12"]).n_units, 12);
        assert_eq!(a(&["in", "--additional-suffix=.txt", "-12"]).n_units, 12);
        // A group that reads as zero reaches `split.c:1576-1579`, the reference's own check
        // after its option loop, word for word and with its `Try` line.
        assert_eq!(
            err(&["in", "-10"]),
            "invalid number of lines: \u{2018}0\u{2019}\nTry 'split --help' for more information."
        );
        assert_eq!(code(&["in", "-10"]), 1);
        assert_eq!(code(&["in", "-12"]), 0);
    }

    /// `NUMBER` of `-l` is `xstrtoimax`, so `0` and a negative number are accepted; the
    /// reference clamps 0 to `SIZE_MAX` lines (`split.c:1360-1363`).
    #[test]
    fn a_line_count_of_zero_or_less_is_refused() {
        // `xdectoimax (…, 0, IDX_MAX, …)` rejects both, with no `Try` line
        // (`split.c:1385`, measured with `cargo xtask gnu-run`).
        assert_eq!(
            err(&["-l", "0"]),
            "invalid number of lines: \u{2018}0\u{2019}"
        );
        assert_eq!(code(&["-l", "0"]), 1);
        assert_eq!(
            err(&["-l", "-1"]),
            "invalid number of lines: \u{2018}-1\u{2019}"
        );
    }

    /// `-b SIZE` and `-C SIZE` take a size with the block-size suffixes, `-l` does not
    /// (`bytes_sizes`/`line_bytes_sizes` vs `xdectoimax`, `split.c:1367-1373`, 748-767).
    #[test]
    fn bytes_and_line_bytes_take_block_sizes_lines_does_not() {
        assert_eq!(a(&["-b", "10"]).n_units, 10);
        assert_eq!(a(&["-b", "1K"]).n_units, 1024);
        // `KB` is SI (1000) while `K` is 1024, as the reference's two size parsers are
        // (measured: `split -b 2KB` cuts 2000-byte pieces, `-b 2K` cuts 2048).
        assert_eq!(a(&["--bytes=2KB"]).n_units, 2000);
        assert_eq!(a(&["-b", "2K"]).n_units, 2048);
        assert_eq!(a(&["-C", "1M"]).n_units, 1024 * 1024);
        assert_eq!(a(&["-b", "8KiB"]).n_units, 8192);
        // `-l 1K` is not a size: `-l` is a plain count (`xdectoimax`)
        assert_eq!(
            err(&["-l", "1K"]),
            "invalid number of lines: \u{2018}1K\u{2019}"
        );
    }

    /// The strategies are mutually exclusive: the reference checks `size_only`/`delimiter`
    /// style conflicts in `split.c:1404-1416`.
    #[test]
    fn splitting_can_be_requested_only_once() {
        assert_eq!(
            err(&["-l", "2", "-b", "3"]),
            "cannot split in more than one way\nTry 'split --help' for more information."
        );
        assert_eq!(code(&["-l", "2", "-b", "3"]), 1);
        // the same option twice is a conflict too: the reference counts the times a
        // strategy was named, not the distinct ones (`split.c:1404-1416`, measured)
        assert_eq!(
            err(&["-l", "2", "-l", "3"]),
            "cannot split in more than one way\nTry 'split --help' for more information."
        );
        assert_eq!(
            err(&["-n", "3", "-l", "2"]),
            "cannot split in more than one way\nTry 'split --help' for more information."
        );
    }

    /// `-n`'s six forms (`split.c:1246-1332`): `N`, `K/N`, `l/N`, `l/K/N`, `r/N`, `r/K/N`.
    #[test]
    fn the_number_forms_are_parsed_into_the_strategy() {
        let x = a(&["-n", "3"]);
        assert_eq!(x.strat, Strat::Number);
        assert_eq!(x.number, NumberType::Chunks);
        assert_eq!(x.n_units, 3);
        assert_eq!(a(&["-n", "2/3"]).number, NumberType::KthChunks);
        assert_eq!(a(&["-n", "2/3"]).k_units, 2);
        assert_eq!(a(&["-n", "l/3"]).number, NumberType::LineChunks);
        assert_eq!(a(&["-n", "l/2/3"]).number, NumberType::KthLineChunks);
        assert_eq!(a(&["-n", "r/3"]).number, NumberType::RoundRobin);
        assert_eq!(a(&["-n", "r/2/3"]).number, NumberType::KthRoundRobin);
    }

    /// The rejections of `-n`, in the reference's wording and with the part it quotes
    /// (`chunk_error`, `split.c:1252-1332`).
    #[test]
    fn the_number_forms_reject_what_the_reference_rejects() {
        assert_eq!(
            err(&["-n", "x"]),
            "invalid number of chunks: \u{2018}x\u{2019}"
        );
        assert_eq!(
            err(&["-n", "1/0"]),
            "invalid number of chunks: \u{2018}0\u{2019}"
        );
        assert_eq!(
            err(&["-n", "0/2"]),
            "invalid chunk number: \u{2018}0\u{2019}"
        );
        // the `l/`/`r/` marker is consumed first, so only the rest is quoted
        assert_eq!(
            err(&["-n", "l/x"]),
            "invalid number of chunks: \u{2018}x\u{2019}"
        );
        assert_eq!(
            err(&["-n", "x/2"]),
            "invalid number of chunks: \u{2018}x/2\u{2019}"
        );
        assert_eq!(
            err(&["-n", "r/1/2/3"]),
            "invalid number of chunks: \u{2018}2/3\u{2019}"
        );
        // `K/N` is legal for `1 <= K <= N`; the reference does not reject `K == N`
        assert!(parsed(&["-n", "2/3"]).is_ok());
    }

    /// The suffix flags: the alphabet, the fixed length, the start value and the
    /// additional suffix (spec card §2, `split.c:1396-1521`).
    #[test]
    fn the_suffix_shape_comes_from_the_suffix_flags() {
        assert_eq!(a(&["-d"]).suffix.alphabet, SuffixAlphabet::Numeric);
        assert_eq!(a(&["-x"]).suffix.alphabet, SuffixAlphabet::Hex);
        assert_eq!(
            a(&["--numeric-suffixes=7"]).suffix.start,
            Some("7".to_string())
        );
        assert_eq!(
            a(&["--hex-suffixes=0f"]).suffix.start,
            Some("f".to_string())
        );
        assert_eq!(
            a(&["--numeric-suffixes=00"]).suffix.start,
            Some("0".to_string())
        );
        assert_eq!(a(&["-a", "3"]).suffix.length, Some(3));
        assert_eq!(
            a(&["--additional-suffix=.txt"]).suffix.additional,
            Some(OsString::from(".txt"))
        );
        // a start value fixes the width at what it needs (spec card §7, pitfall 3)
        assert_eq!(a(&["--numeric-suffixes=7"]).suffix.length, Some(2));
    }

    /// `-a` is `xdectoimax (…, 0, IDX_MAX, …)`: the messages and the accepted spellings
    /// the reference gives (measured with `cargo xtask gnu-run`).
    #[test]
    fn the_suffix_length_rejects_what_the_reference_rejects() {
        assert_eq!(
            err(&["-a", "x"]),
            "invalid suffix length: \u{2018}x\u{2019}"
        );
        assert_eq!(
            err(&["-a", "-1"]),
            "invalid suffix length: \u{2018}-1\u{2019}: Numerical result out of range"
        );
        assert_eq!(
            err(&["-a", "99999999999999999999999999"]),
            "invalid suffix length: \u{2018}99999999999999999999999999\u{2019}: Value too large for defined data type"
        );
        // A value past what any integer type holds answers the same way. Measured on 9.4,
        // where `0444444444400044444444000444404444444400000` is 43 digits:
        //
        // ===== split -a 044…0 in =====   (exit 1)
        // split: invalid suffix length: ‘044…0’: Value too large for defined data type
        // ===== split -000a044…0 in =====
        // split: invalid suffix length: ‘044…0’: Value too large for defined data type
        //
        // the second because glibc reads `-0` `-0` `-a044…0` out of that cluster (the
        // optstring lists the digits as options), and the long form likewise.
        const HUGE: &str = "0444444444400044444444000444404444444400000";
        let want = format!(
            "invalid suffix length: \u{2018}{HUGE}\u{2019}: Value too large for defined data type"
        );
        assert_eq!(err(&["-a", HUGE]), want);
        let cluster = format!("-000a{HUGE}");
        let long = format!("--suffix-length={HUGE}");
        assert_eq!(err(&[cluster.as_str()]), want);
        assert_eq!(err(&[long.as_str()]), want);
        assert_eq!(
            err(&["-a", "18446744073709551616"]),
            "invalid suffix length: \u{2018}18446744073709551616\u{2019}: Value too large for defined data type"
        );
        // `-a 0` is the default, and a leading sign or space is accepted
        assert_eq!(a(&["-a", "0"]).suffix.length, None);
        assert_eq!(a(&["-a", "+5"]).suffix.length, Some(5));
    }

    /// Spec card §7, pitfall 3: with `-n`, the width is computed from the number of
    /// files, and a user `-a` below it is the reference's `needs to be at least`.
    #[test]
    fn the_number_of_files_pre_computes_the_suffix_width() {
        assert_eq!(a(&["-n", "100"]).suffix.length, Some(2));
        assert_eq!(a(&["-n", "1000"]).suffix.length, Some(3));
        assert_eq!(
            a(&["-n", "100"]).suffix.alphabet,
            SuffixAlphabet::Alphabetic
        );
        assert_eq!(
            err(&["-a", "1", "-n", "27"]),
            "the suffix length needs to be at least 2"
        );
        assert_eq!(code(&["-a", "1", "-n", "27"]), 1);
        assert_eq!(
            err(&["-d", "-a", "1", "-n", "101"]),
            "the suffix length needs to be at least 3"
        );
    }

    /// `--additional-suffix` must not contain a `/`, and this is one of the rejections
    /// that carries the `Try` line (`split.c:1471-1479`).
    #[test]
    fn an_additional_suffix_with_a_separator_is_refused() {
        assert_eq!(
            err(&["--additional-suffix=/x"]),
            "invalid suffix \u{2018}/x\u{2019}, contains directory separator\nTry 'split --help' for more information."
        );
        assert_eq!(code(&["--additional-suffix=/x"]), 1);
        // an empty one is no different from none at all
        assert_eq!(
            a(&["--additional-suffix="]).suffix.additional,
            Some(OsString::from(""))
        );
    }

    /// A start value the alphabet cannot hold: the reference quotes the value and prints
    /// the `Try` line (`split.c:1501-1509`).
    #[test]
    fn a_start_value_must_belong_to_the_alphabet() {
        assert_eq!(
            err(&["--numeric-suffixes=g"]),
            "\u{2018}g\u{2019}: invalid start value for numerical suffix\nTry 'split --help' for more information."
        );
        assert_eq!(code(&["--numeric-suffixes=g"]), 1);
        assert_eq!(
            err(&["--hex-suffixes=g"]),
            "\u{2018}g\u{2019}: invalid start value for hexadecimal suffix\nTry 'split --help' for more information."
        );
        // a start value in the wrong alphabet is the reference's message with the `Try`
        // line (`split.c:1501-1509`): `0f` is not a decimal number.
        assert_eq!(
            err(&["--numeric-suffixes=0f"]),
            "\u{2018}0f\u{2019}: invalid start value for numerical suffix\nTry 'split --help' for more information."
        );
        assert_eq!(code(&["--numeric-suffixes=0f"]), 1);
        // `--numeric-suffixes 5` takes no value: glibc's `optional_argument` binds only
        // the attached one, so `5` becomes the input operand (measured, `split.c:1544-1556`)
        let x = a(&["--numeric-suffixes", "5"]);
        assert_eq!(x.suffix.start, None);
        assert_eq!(x.input, OsString::from("5"));
    }

    /// `-t CHAR`: one byte, with the C escapes the reference expands, `\0` for NUL;
    /// empty and multi-character are the reference's own messages (`split.c:1409-1412`,
    /// 1425-1428).
    #[test]
    fn the_separator_is_one_byte_after_the_escape() {
        // Only the two-character `\0` means NUL; every other single character is itself
        // (`split.c:1392-1395`), and two other characters are an error.
        assert_eq!(a(&["-t", "x"]).eol, 0x78);
        assert_eq!(a(&["-t", "\\0"]).eol, 0);
        assert_eq!(a(&["-t", "0"]).eol, 0x30);
        assert_eq!(a(&["-t", "n"]).eol, 0x6e);
        assert_eq!(
            err(&["-t", "ab"]),
            "multi-character separator \u{2018}ab\u{2019}"
        );
        assert_eq!(
            err(&["-t", "ab"]),
            "multi-character separator \u{2018}ab\u{2019}"
        );
        assert_eq!(err(&["-t", ""]), "empty record separator");
    }

    /// The operands: `INPUT`, then the optional `PREFIX`, and nothing after that
    /// (`split.c:1536-1542`, `extra operand` with the `Try` line).
    #[test]
    fn two_operands_are_input_and_prefix_and_a_third_is_an_error() {
        let x = a(&["in.txt", "pre"]);
        assert_eq!(x.input, OsString::from("in.txt"));
        assert_eq!(x.prefix, OsString::from("pre"));
        assert_eq!(
            err(&["a", "b", "c"]),
            "extra operand \u{2018}c\u{2019}\nTry 'split --help' for more information."
        );
        assert_eq!(code(&["a", "b", "c"]), 1);
        // `-` as the operand is the stage input, not a file named `-`
        assert_eq!(a(&["-"]).input, OsString::from("-"));
    }

    /// `--` ends the options: everything after it is an operand (`split.c`'s optstring,
    /// glibc's getopt). Measured: `split -- -2` reads the file named `-2`.
    #[test]
    fn a_double_dash_makes_the_rest_operands() {
        let x = a(&["--", "-2"]);
        assert_eq!(x.input, OsString::from("-2"));
        assert_eq!(
            x.n_units, 1000,
            "the digits after `--` are a file name, not `-l 2`"
        );
    }

    /// The flags that only answer with the applet's own text: they short-circuit the
    /// option loop (glibc's `exit` inside it), so nothing else is examined.
    #[test]
    fn help_and_version_short_circuit_the_run() {
        assert_eq!(a(&["--help"]).display, Some(Display::Help));
        assert_eq!(a(&["--version"]).display, Some(Display::Version));
        // a bad option after them is never reached
        assert_eq!(a(&["--help", "-l", "x"]).display, Some(Display::Help));
    }

    /// Spec card §3: `--filter` stays visible and is refused as out of scope.
    #[test]
    fn the_filter_flag_is_out_of_scope() {
        assert_eq!(
            err(&["--filter=cat"]),
            "option '--filter' is not supported by gvnix yet\nTry 'split --help' for more information."
        );
    }

    /// `-e`, `-u` and `--verbose` change no strategy and no name: they are recorded and
    /// nothing else (spec card §2, §7: `-u` has no effect on what is written).
    #[test]
    fn the_plain_flags_only_record_themselves() {
        let x = a(&["-e", "-u", "--verbose", "-l", "5"]);
        assert!(x.elide);
        assert!(x.unbuffered);
        assert!(x.verbose);
        assert_eq!(x.n_units, 5);
        assert_eq!(x.strat, Strat::Lines);
    }

    /// A start value reaches the generator, with the width the reference would use:
    /// `--numeric-suffixes=7` is `x07, x08, …` (spec card §7, pitfall 3 — the width and
    /// the start are the core's `SuffixGen`'s business, not ours).
    #[test]
    fn a_start_value_is_kept_with_a_fixed_length() {
        let x = a(&["--numeric-suffixes=7"]);
        assert_eq!(x.suffix.alphabet, SuffixAlphabet::Numeric);
        assert_eq!(x.suffix.length, Some(2));
        assert_eq!(x.suffix.start, Some("7".to_string()));
        assert_eq!(x.suffix.additional, None);
    }

    /// `-d` on its own changes the alphabet only: the length stays automatic and the start
    /// stays default (`split.c:1544-1556`, where `optarg` is read only when there is one).
    #[test]
    fn a_bare_suffix_flag_sets_no_start() {
        assert_eq!(a(&["-d"]).suffix.start, None);
        assert_eq!(a(&["-d"]).suffix.length, None);
        // `--numeric-suffixes=` is the empty start: widening off, beginning at `x00`.
        assert_eq!(a(&["--numeric-suffixes="]).suffix.start, None);
        assert_eq!(a(&["--numeric-suffixes="]).suffix.length, Some(2));
    }

    /// The unknown option, the missing argument: the core's model of glibc owns these
    /// messages, and both carry the `Try` line (04 §2).
    #[test]
    fn unknown_options_are_the_cores_to_say() {
        assert_eq!(
            err(&["-Q"]),
            "invalid option -- 'Q'\nTry 'split --help' for more information."
        );
        assert_eq!(code(&["-Q"]), 1);
        assert_eq!(
            err(&["-t"]),
            "option requires an argument -- 't'\nTry 'split --help' for more information."
        );
        assert_eq!(
            err(&["--no-such-thing"]),
            "unrecognized option '--no-such-thing'\nTry 'split --help' for more information."
        );
    }
}
