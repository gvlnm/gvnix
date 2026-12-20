//! `command()` (from upstream `uu_app()`) and `parse()`.
//!
//! clap defines the options (for `--help`, the core's glibc-style usage check and the
//! G11 option list); the values are read by [`walk`], a `getopt_long` walk over the raw
//! arguments in GNU's order. GNU `sort` treats its arguments in order: `-k` keys and the
//! obsolete `+POS1 [-POS2]` keys form one list, an error is reported at the option that
//! causes it, and a later `-S` wins only when larger. clap's matches lose that order.

use crate::keys::{self, Blanks, Key};
use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2):
//   -b, -d, -f, -i — ignore blanks / dictionary / fold case / ignore non-printing
//   -g, -h, -M, -n, -V, -R — general numeric / human / month / numeric / version / random
//   -k, --key=KEYDEF — GNU key specs incl. per-key options; structured input: field names
//   -t, --field-separator, -r, -s, -u, -c, -C, --check, -m, -o, -S, -T, -z
//   --parallel=N, --files0-from=F, --debug, --batch-size=NMERGE, --sort=WORD,
//   --random-source=FILE
// Out of scope (listed, rejected): --compress-program.

/// `--check`, `-c`, `-C`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    /// `-c`: report the first disorder.
    Diagnose,
    /// `-C`: exit status only.
    Quiet,
}

#[derive(Clone, Debug)]
pub struct SortArgs {
    /// FILE operands (empty: stdin). Not used with `--files0-from`.
    pub files: Vec<OsString>,
    pub files0_from: Option<OsString>,
    /// The keys compared, in order, after GNU's inheritance of global options; the global
    /// key itself when no `-k` was given but an ordering option was.
    pub keys: Vec<Key>,
    /// The global options as a key (for `--debug`'s warnings).
    pub gkey: Key,
    /// `keys` is just the global key.
    pub gkey_only: bool,
    /// `-r` for the last-resort comparison.
    pub reverse: bool,
    pub stable: bool,
    pub unique: bool,
    pub merge: bool,
    pub check: Option<Check>,
    pub outfile: Option<OsString>,
    /// `-t`: the field separator; `None` = blank-to-non-blank transitions.
    pub tab: Option<u8>,
    /// `-z`: NUL; otherwise newline.
    pub eol: u8,
    /// `-S` in bytes (the largest given).
    pub buffer_bytes: Option<u64>,
    /// `-S N%` (the largest given), resolved against physical memory at run time.
    pub buffer_percent: Option<u64>,
    pub tmp_dirs: Vec<OsString>,
    /// `--batch-size`.
    pub nmerge: usize,
    /// `--batch-size`'s argument as given (checked against the descriptor limit at run time).
    pub nmerge_arg: Option<String>,
    pub random_source: Option<OsString>,
    /// Some key is `-R`.
    pub need_random: bool,
    pub debug: bool,
    /// `--parallel`: threads that sort a buffer (`store::sort_threads`).
    pub parallel: Option<usize>,
    /// A check GNU makes after reading `--files0-from` (whose errors come first): the
    /// message to report then, exit 2.
    pub deferred: Option<String>,
}

impl SortArgs {
    /// Some key names a field of structured input (`-k size`).
    pub fn named_keys(&self) -> bool {
        self.keys.iter().any(|k| k.field.is_some())
    }
}

/// GNU's default `--batch-size`.
pub const NMERGE_DEFAULT: usize = 16;
/// The largest `--batch-size`: GNU allows the descriptor limit less 3; gvnix assumes the
/// usual Linux soft limit of 1048576 (RLIMIT_NOFILE is not available to applets).
pub const NMERGE_MAX: usize = 1_048_576 - 3;

mod opt {
    pub const IGNORE_LEADING_BLANKS: &str = "ignore-leading-blanks";
    pub const CHECK: &str = "check";
    pub const CHECK_C: &str = "check-c";
    pub const CHECK_SILENT: &str = "check-silent";
    pub const COMPRESS_PROGRAM: &str = "compress-program";
    pub const DEBUG: &str = "debug";
    pub const DICTIONARY_ORDER: &str = "dictionary-order";
    pub const IGNORE_CASE: &str = "ignore-case";
    pub const FILES0_FROM: &str = "files0-from";
    pub const GENERAL_NUMERIC: &str = "general-numeric-sort";
    pub const IGNORE_NONPRINTING: &str = "ignore-nonprinting";
    pub const KEY: &str = "key";
    pub const MERGE: &str = "merge";
    pub const MONTH: &str = "month-sort";
    pub const NUMERIC: &str = "numeric-sort";
    pub const HUMAN_NUMERIC: &str = "human-numeric-sort";
    pub const VERSION_SORT: &str = "version-sort";
    pub const RANDOM: &str = "random-sort";
    pub const RANDOM_SOURCE: &str = "random-source";
    pub const SORT: &str = "sort";
    pub const OUTPUT: &str = "output";
    pub const REVERSE: &str = "reverse";
    pub const STABLE: &str = "stable";
    pub const BATCH_SIZE: &str = "batch-size";
    pub const BUFFER_SIZE: &str = "buffer-size";
    pub const SEPARATOR: &str = "field-separator";
    pub const TMP_DIR: &str = "temporary-directory";
    pub const UNIQUE: &str = "unique";
    pub const ZERO: &str = "zero-terminated";
    pub const PARALLEL: &str = "parallel";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
    pub const Y: &str = "y";
    pub const FILES: &str = "files";
}

fn flag(
    id: &'static str,
    short: Option<char>,
    long: Option<&'static str>,
    help: &'static str,
) -> Arg {
    let mut a = Arg::new(id).help(help).action(ArgAction::SetTrue);
    if let Some(s) = short {
        a = a.short(s);
    }
    if let Some(l) = long {
        a = a.long(l);
    }
    a
}

fn valued(
    id: &'static str,
    short: Option<char>,
    long: &'static str,
    name: &'static str,
    help: &'static str,
) -> Arg {
    let mut a = Arg::new(id)
        .long(long)
        .value_name(name)
        .help(help)
        .action(ArgAction::Append)
        .num_args(1)
        .allow_hyphen_values(true)
        .value_parser(value_parser!(OsString));
    if let Some(s) = short {
        a = a.short(s);
    }
    a
}

const DIGIT_IDS: [&str; 10] = ["d0", "d1", "d2", "d3", "d4", "d5", "d6", "d7", "d8", "d9"];

// upstream: src/uu/sort/src/sort.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uu_app`,
// adapted: GNU's long-option order and help text, no uucore localization, `-c`/`-C` apart
// from `--check` as in GNU, the hidden `-y` and the `-0`…`-9` of the obsolete `-POS2`)
pub fn command() -> clap::Command {
    use opt::*;
    let mut c = clap::Command::new("sort")
        .version(<crate::Sort as AppletImpl>::META.version)
        .about(
            "Write sorted concatenation of all FILE(s) to standard output.\n\n\
             With no FILE, or when FILE is -, read standard input.",
        )
        .override_usage("sort [OPTION]... [FILE]...\n       sort [OPTION]... --files0-from=F")
        .after_help(
            "KEYDEF is F[.C][OPTS][,F[.C][OPTS]] for start and stop position, where F is a\n\
             field number and C a character position in the field; both are origin 1, and\n\
             the stop position defaults to the line's end.  If neither -t nor -b is in\n\
             effect, characters in a field are counted from the beginning of the preceding\n\
             whitespace.  OPTS is one or more single-letter ordering options [bdfgiMhnRrV],\n\
             which override global ordering options for that key.  If no key is given, use\n\
             the entire line as the key.  Use --debug to diagnose incorrect key usage.\n\
             With structured input (rows), KEYDEF may also be a field name: -k size.\n\n\
             SIZE may be followed by the following multiplicative suffixes:\n\
             % 1% of memory, b 1, K 1024 (default), and so on for M, G, T, P, E, Z, Y, R, Q.\n\n\
             *** WARNING ***\n\
             The locale specified by the environment affects sort order.\n\
             Set LC_ALL=C to get the traditional sort order that uses\n\
             native byte values.",
        )
        .infer_long_args(true)
        .disable_help_flag(true)
        .disable_version_flag(true)
        .args_override_self(true)
        .arg(flag(
            IGNORE_LEADING_BLANKS,
            Some('b'),
            Some(IGNORE_LEADING_BLANKS),
            "ignore leading blanks",
        ))
        .arg(
            Arg::new(CHECK)
                .long(CHECK)
                .value_name("WORD")
                .num_args(0..=1)
                .require_equals(true)
                .action(ArgAction::Append)
                .value_parser(value_parser!(String))
                .help(
                    "check for sorted input; do not sort (--check=quiet, --check=silent: \
                     like -C; --check=diagnose-first: like -c)",
                ),
        )
        .arg(valued(
            COMPRESS_PROGRAM,
            None,
            COMPRESS_PROGRAM,
            "PROG",
            "compress temporaries with PROG; decompress them with PROG -d \
             (not supported by gvnix yet)",
        ))
        .arg(flag(
            DEBUG,
            None,
            Some(DEBUG),
            "annotate the part of the line used to sort, and warn about questionable \
             usage to stderr",
        ))
        .arg(flag(
            DICTIONARY_ORDER,
            Some('d'),
            Some(DICTIONARY_ORDER),
            "consider only blanks and alphanumeric characters",
        ))
        .arg(flag(
            IGNORE_CASE,
            Some('f'),
            Some(IGNORE_CASE),
            "fold lower case to upper case characters",
        ))
        .arg(valued(
            FILES0_FROM,
            None,
            FILES0_FROM,
            "F",
            "read input from the files specified by NUL-terminated names in file F; \
             If F is - then read names from standard input",
        ))
        .arg(flag(
            GENERAL_NUMERIC,
            Some('g'),
            Some(GENERAL_NUMERIC),
            "compare according to general numerical value",
        ))
        .arg(flag(
            IGNORE_NONPRINTING,
            Some('i'),
            Some(IGNORE_NONPRINTING),
            "consider only printable characters",
        ))
        .arg(valued(
            KEY,
            Some('k'),
            KEY,
            "KEYDEF",
            "sort via a key; KEYDEF gives location and type",
        ))
        .arg(flag(
            MERGE,
            Some('m'),
            Some(MERGE),
            "merge already sorted files; do not sort",
        ))
        .arg(flag(
            MONTH,
            Some('M'),
            Some(MONTH),
            "compare (unknown) < 'JAN' < ... < 'DEC'",
        ))
        .arg(flag(
            NUMERIC,
            Some('n'),
            Some(NUMERIC),
            "compare according to string numerical value",
        ))
        .arg(flag(
            HUMAN_NUMERIC,
            Some('h'),
            Some(HUMAN_NUMERIC),
            "compare human readable numbers (e.g., 2K 1G)",
        ))
        .arg(flag(
            VERSION_SORT,
            Some('V'),
            Some(VERSION_SORT),
            "natural sort of (version) numbers within text",
        ))
        .arg(flag(
            RANDOM,
            Some('R'),
            Some(RANDOM),
            "shuffle, but group identical keys.  See shuf(1)",
        ))
        .arg(valued(
            RANDOM_SOURCE,
            None,
            RANDOM_SOURCE,
            "FILE",
            "get random bytes from FILE",
        ))
        .arg(valued(
            SORT,
            None,
            SORT,
            "WORD",
            "sort according to WORD: general-numeric -g, human-numeric -h, month -M, \
             numeric -n, random -R, version -V",
        ))
        .arg(valued(
            OUTPUT,
            Some('o'),
            OUTPUT,
            "FILE",
            "write result to FILE instead of standard output",
        ))
        .arg(flag(
            REVERSE,
            Some('r'),
            Some(REVERSE),
            "reverse the result of comparisons",
        ))
        .arg(flag(
            STABLE,
            Some('s'),
            Some(STABLE),
            "stabilize sort by disabling last-resort comparison",
        ))
        .arg(valued(
            BATCH_SIZE,
            None,
            BATCH_SIZE,
            "NMERGE",
            "merge at most NMERGE inputs at once; for more use temp files",
        ))
        .arg(valued(
            BUFFER_SIZE,
            Some('S'),
            BUFFER_SIZE,
            "SIZE",
            "use SIZE for main memory buffer",
        ))
        .arg(valued(
            SEPARATOR,
            Some('t'),
            SEPARATOR,
            "SEP",
            "use SEP instead of non-blank to blank transition",
        ))
        .arg(valued(
            TMP_DIR,
            Some('T'),
            TMP_DIR,
            "DIR",
            "use DIR for temporaries, not $TMPDIR or /tmp; multiple options specify \
             multiple directories",
        ))
        .arg(flag(
            UNIQUE,
            Some('u'),
            Some(UNIQUE),
            "with -c, check for strict ordering; without -c, output only the first of an \
             equal run",
        ))
        .arg(flag(
            ZERO,
            Some('z'),
            Some(ZERO),
            "line delimiter is NUL, not newline",
        ))
        .arg(valued(
            PARALLEL,
            None,
            PARALLEL,
            "N",
            "change the number of sorts run concurrently to N",
        ))
        .arg(flag(HELP, None, Some(HELP), "display this help and exit").action(ArgAction::Help))
        .arg(
            flag(
                VERSION,
                None,
                Some(VERSION),
                "output version information and exit",
            )
            .action(ArgAction::Version),
        )
        .arg(flag(
            CHECK_C,
            Some('c'),
            None,
            "check for sorted input; do not sort",
        ))
        .arg(flag(
            CHECK_SILENT,
            Some('C'),
            None,
            "like -c, but do not report first bad line",
        ))
        .arg(
            Arg::new(Y)
                .short('y')
                .hide(true)
                .action(ArgAction::Append)
                .num_args(1)
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString)),
        )
        .arg(
            Arg::new(FILES)
                .hide(true)
                .action(ArgAction::Append)
                .value_parser(value_parser!(OsString)),
        );
    // the `-POS2` of the obsolete `+POS1 -POS2`; the walk rejects them anywhere else, as
    // getopt does (`sort -5`: "invalid option -- '5'")
    for (id, d) in DIGIT_IDS.iter().zip('0'..='9') {
        c = c.arg(Arg::new(*id).short(d).hide(true).action(ArgAction::Count));
    }
    c
}

/// What an option does with an argument (getopt).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Has {
    No,
    Required,
    Optional,
}

/// GNU's `long_options`, in its order.
const LONGS: &[(&str, Has)] = &[
    ("ignore-leading-blanks", Has::No),
    ("check", Has::Optional),
    ("compress-program", Has::Required),
    ("debug", Has::No),
    ("dictionary-order", Has::No),
    ("ignore-case", Has::No),
    ("files0-from", Has::Required),
    ("general-numeric-sort", Has::No),
    ("ignore-nonprinting", Has::No),
    ("key", Has::Required),
    ("merge", Has::No),
    ("month-sort", Has::No),
    ("numeric-sort", Has::No),
    ("human-numeric-sort", Has::No),
    ("version-sort", Has::No),
    ("random-sort", Has::No),
    ("random-source", Has::Required),
    ("sort", Has::Required),
    ("output", Has::Required),
    ("reverse", Has::No),
    ("stable", Has::No),
    ("batch-size", Has::Required),
    ("buffer-size", Has::Required),
    ("field-separator", Has::Required),
    ("temporary-directory", Has::Required),
    ("unique", Has::No),
    ("zero-terminated", Has::No),
    ("parallel", Has::Required),
    ("help", Has::No),
    ("version", Has::No),
];

/// The short options that take an argument, and those that do not.
const SHORT_ARG: &[u8] = b"koSTty";
const SHORT_FLAGS: &[u8] = b"bcCdfghimMnrRsuVz";

/// One event of the walk.
#[derive(Debug)]
enum Ev {
    /// A short option, or a long one with a short form (as that letter); the second field
    /// says whether it was spelled long (GNU names the option so in some messages).
    Opt(char, bool, Option<OsString>),
    /// A long option without a short form (by full name).
    Long(&'static str, Option<OsString>),
    Operand(OsString),
    /// An operand starting with `+`, and the next argument when it is `-<digit>…` (the
    /// obsolete `+POS1 -POS2`).
    Plus(OsString, Option<OsString>),
    /// A short option getopt rejects (not in `short_options`): like GNU, the error is
    /// reported when the loop reaches this argument, not when it is scanned — a `-POS2`
    /// consumed by the `+POS1` case before it can be an error at a later one.
    BadOpt(char),
}

fn lookup_long(name: &str) -> Option<(&'static str, Has)> {
    if let Some(&(n, h)) = LONGS.iter().find(|(n, _)| *n == name) {
        return Some((n, h));
    }
    let mut found = None;
    for &(n, h) in LONGS {
        if n.starts_with(name) {
            if found.is_some() {
                return None; // ambiguous: the core reported it before parse()
            }
            found = Some((n, h));
        }
    }
    found
}

fn short_of(long: &str) -> Option<char> {
    Some(match long {
        "ignore-leading-blanks" => 'b',
        "dictionary-order" => 'd',
        "ignore-case" => 'f',
        "general-numeric-sort" => 'g',
        "ignore-nonprinting" => 'i',
        "key" => 'k',
        "merge" => 'm',
        "month-sort" => 'M',
        "numeric-sort" => 'n',
        "human-numeric-sort" => 'h',
        "version-sort" => 'V',
        "random-sort" => 'R',
        "output" => 'o',
        "reverse" => 'r',
        "stable" => 's',
        "buffer-size" => 'S',
        "field-separator" => 't',
        "temporary-directory" => 'T',
        "unique" => 'u',
        "zero-terminated" => 'z',
        _ => return None,
    })
}

fn bytes_of(s: &OsStr) -> &[u8] {
    s.as_encoded_bytes()
}

/// The tail of `s` after `n` bytes (`n` follows ASCII option characters).
fn tail_os(s: &OsStr, n: usize) -> OsString {
    crate::platform::os_from_bytes(bytes_of(s)[n..].to_vec())
}

fn is_minus_digit(a: &OsStr) -> bool {
    let b = bytes_of(a);
    b.len() >= 2 && b[0] == b'-' && b[1].is_ascii_digit()
}

/// getopt_long with GNU sort's `"-bcCdfghik:mMno:rRsS:t:T:uVy:z"` (operands are returned
/// in order) over the arguments the core validated.
fn walk(args: &[OsString], posixly_correct: bool) -> Result<Vec<Ev>, UsageError> {
    let mut ev = Vec::new();
    let mut i = 0;
    let mut operands_seen = false;
    while i < args.len() {
        let a = &args[i];
        let b = bytes_of(a);
        i += 1;
        if b == b"--" {
            ev.extend(args[i..].iter().cloned().map(Ev::Operand));
            break;
        }
        if posixly_correct && operands_seen {
            ev.push(Ev::Operand(a.clone()));
            continue;
        }
        if b.len() < 2 || b[0] != b'-' {
            operands_seen = true;
            if b.first() == Some(&b'+') {
                let minus = args.get(i).filter(|n| is_minus_digit(n)).cloned();
                if minus.is_some() {
                    i += 1;
                }
                ev.push(Ev::Plus(a.clone(), minus));
            } else {
                ev.push(Ev::Operand(a.clone()));
            }
            continue;
        }
        if let Some(body) = b.strip_prefix(b"--") {
            let (name, inline) = match body.iter().position(|&c| c == b'=') {
                Some(p) => (&body[..p], Some(tail_os(a, 2 + p + 1))),
                None => (body, None),
            };
            let name = String::from_utf8_lossy(name); // lint: allow(lossy) option names are ASCII
            let Some((long, has)) = lookup_long(&name) else {
                continue;
            };
            let val = match has {
                Has::No => None,
                Has::Optional => inline,
                Has::Required => match inline {
                    Some(v) => Some(v),
                    None => {
                        let v = args.get(i).cloned();
                        i += 1;
                        v
                    }
                },
            };
            match short_of(long) {
                Some(c) => ev.push(Ev::Opt(c, true, val)),
                None => ev.push(Ev::Long(long, val)),
            }
            continue;
        }
        // a cluster of short options
        let mut j = 1;
        while j < b.len() {
            let c = b[j];
            j += 1;
            if SHORT_ARG.contains(&c) {
                let val = if j < b.len() {
                    Some(tail_os(a, j))
                } else {
                    let v = args.get(i).cloned();
                    i += 1;
                    // `-y` in its own argument takes the next one only when it is all
                    // digits (Solaris compatibility); otherwise that one is an operand
                    if c == b'y'
                        && v.as_ref()
                            .is_some_and(|v| !bytes_of(v).iter().all(u8::is_ascii_digit))
                    {
                        i -= 1;
                    }
                    v
                };
                ev.push(Ev::Opt(char::from(c), false, val));
                break;
            }
            if SHORT_FLAGS.contains(&c) {
                ev.push(Ev::Opt(char::from(c), false, None));
                continue;
            }
            // `-5` etc. outside `+POS1 -POS2`: reported when the loop gets here (sort.c:
            // getopt_long's error for this argument), not while scanning further arguments
            ev.push(Ev::BadOpt(char::from(c)));
            break;
        }
    }
    Ok(ev)
}

/// gnulib's `strtol_error` kinds, as `xstrtol-error.c:57-74` turns them into messages.
#[derive(Debug, PartialEq, Eq)]
enum NumErr {
    Invalid,
    Suffix,
    Overflow,
}

fn strtol_fatal(e: NumErr, opt: &str, v: &str) -> UsageError {
    let m = match e {
        NumErr::Invalid => format!("invalid {opt} argument '{v}'"),
        NumErr::Suffix => format!("invalid suffix in {opt} argument '{v}'"),
        NumErr::Overflow => format!("{opt} argument '{v}' too large"),
    };
    UsageError::fatal(m, 2)
}

/// `strtoumax`: optional white space and `+`, then digits. `None`: no digits, or a `-`.
/// The value is `None` on overflow.
fn leading_u64(s: &str) -> Option<(Option<u64>, &str)> {
    let t = s.trim_start_matches([' ', '\t', '\n', '\x0b', '\x0c', '\r']);
    if t.starts_with('-') {
        return None;
    }
    let t = t.strip_prefix('+').unwrap_or(t);
    let n = t.bytes().take_while(u8::is_ascii_digit).count();
    if n == 0 {
        return None;
    }
    Some((t[..n].parse::<u64>().ok(), &t[n..]))
}

/// What `-S SIZE` asks for.
#[derive(Debug, PartialEq, Eq)]
enum Size {
    Bytes(u64),
    Percent(u64),
}

/// `-S SIZE`: a number and an optional suffix — `b` bytes, `%` of physical memory, `K`
/// (the default unit), `M`, `G`, `T`, `P`, `E`, `Z`, `Y`, `R`, `Q` (`k`, `m`, `g`, `t`
/// too) — or a suffix alone (one unit). `specify_sort_size` (sort.c:1384) is
/// `xstrtoumax (s, &suffix, 10, &n, "EgGkKmMPQRtTYZ")` plus the `b`/`%` reading
/// (:1396), and the kind reported is `xstrtol.c`'s: an overflow of the number does
/// not stop the scan, and an invalid suffix character is OR-ed onto it (:117, :138,
/// :242) — which is the kind `xstrtol-error.c:66-69` prints as "invalid suffix in".
fn parse_sort_size(s: &str) -> Result<Size, NumErr> {
    const UNITS: &str = "EgGkKmMPQRtTYZ";
    let (v, rest, digits) = match leading_u64(s) {
        Some((v, rest)) => (v, rest, true),
        None => {
            let t = s.trim_start_matches([' ', '\t', '\n', '\x0b', '\x0c', '\r']);
            match t.chars().next() {
                Some(c) if UNITS.contains(c) => (Some(1), t, false),
                _ => return Err(NumErr::Invalid),
            }
        }
    };
    let mut cs = rest.chars();
    let Some(c) = cs.next() else {
        // no suffix character at all: the default unit is KiB
        let Some(v) = v else {
            return Err(NumErr::Overflow);
        };
        return v.checked_mul(1024).map(Size::Bytes).ok_or(NumErr::Overflow);
    };
    let more = cs.next().is_some();
    let pow = match c {
        // `b` and `%` are not in xstroumax's set: they arrive as
        // LONGINT_INVALID_SUFFIX_CHAR, which specify_sort_size reads as bytes and
        // percent only for a value that fits (`ISDIGIT (suffix[-1]) && !suffix[1]`,
        // sort.c:1397) — an overflowing number stays an invalid suffix.
        'b' | '%' if digits && !more => match v {
            Some(v) => {
                return Ok(if c == 'b' {
                    Size::Bytes(v)
                } else {
                    Size::Percent(v)
                });
            }
            None => return Err(NumErr::Suffix),
        },
        'k' | 'K' => 1,
        'm' | 'M' => 2,
        'g' | 'G' => 3,
        't' | 'T' => 4,
        'P' => 5,
        'E' => 6,
        'Z' => 7,
        'Y' => 8,
        'R' => 9,
        'Q' => 10,
        _ => return Err(NumErr::Suffix),
    };
    // a character left after a valid suffix (:242) is reported before the arithmetic
    if more {
        return Err(NumErr::Suffix);
    }
    let mut n = v.ok_or(NumErr::Overflow)?;
    for _ in 0..pow {
        n = n.checked_mul(1024).ok_or(NumErr::Overflow)?;
    }
    Ok(Size::Bytes(n))
}

/// `xstrtoumax (s, nullptr, 10, &n, "")` — the call `specify_nmerge` (sort.c:1330)
/// and `specify_nthreads` (:1445) make for `--batch-size` and `--parallel`: no suffix
/// is valid, so anything left after the digits is LONGINT_INVALID_SUFFIX_CHAR
/// (xstrtol.c:135), OR-ed with an overflow of the digits (:117); the suffix kind is
/// what xstrtol-error prints for either (:234). A leading `-` is invalid, not a
/// negative number (:98).
fn plain_u64(s: &str) -> Result<u64, NumErr> {
    match leading_u64(s) {
        None => Err(NumErr::Invalid),
        Some((_, rest)) if !rest.is_empty() => Err(NumErr::Suffix),
        Some((None, _)) => Err(NumErr::Overflow),
        Some((Some(v), _)) => Ok(v),
    }
}

/// gnulib `argmatch`: exact, or an unambiguous prefix (prefixes naming one value are fine).
fn argmatch<T: Copy + PartialEq>(arg: &str, table: &[(&str, T)]) -> Result<T, bool> {
    if let Some((_, v)) = table.iter().find(|(n, _)| *n == arg) {
        return Ok(*v);
    }
    let mut found: Option<T> = None;
    for (n, v) in table {
        if n.starts_with(arg) {
            match found {
                None => found = Some(*v),
                Some(f) if f == *v => {}
                Some(_) => return Err(true),
            }
        }
    }
    found.ok_or(false)
}

/// `argmatch_die`: the message, "Valid arguments are:", one line per value; status 1.
fn argmatch_error<T: Copy + PartialEq>(
    opt: &str,
    arg: &str,
    amb: bool,
    table: &[(&str, T)],
    utf8: bool,
) -> UsageError {
    let quote_arg = |s: &str| keys::quote_l(s, utf8);
    let mut m = format!(
        "{} argument {} for {}\nValid arguments are:",
        if amb { "ambiguous" } else { "invalid" },
        quote_arg(arg),
        quote_arg(opt)
    );
    let mut i = 0;
    while i < table.len() {
        let v = table[i].1;
        let mut names = vec![quote_arg(table[i].0)];
        let mut j = i + 1;
        while j < table.len() && table[j].1 == v {
            names.push(quote_arg(table[j].0));
            j += 1;
        }
        m.push_str(&format!("\n  - {}", names.join(", ")));
        i = j;
    }
    UsageError::new(m).with_code(1)
}

const SORT_WORDS: &[(&str, u8)] = &[
    ("general-numeric", b'g'),
    ("human-numeric", b'h'),
    ("month", b'M'),
    ("numeric", b'n'),
    ("random", b'R'),
    ("version", b'V'),
];

const CHECK_WORDS: &[(&str, u8)] = &[("quiet", b'C'), ("silent", b'C'), ("diagnose-first", b'c')];

fn lossy(s: &OsStr) -> String {
    s.to_string_lossy().into_owned() // lint: allow(lossy) option values for messages and numbers
}

fn incompatible(opts: &str) -> UsageError {
    UsageError::fatal(format!("options '-{opts}' are incompatible"), 2)
}

/// GNU reports a bad `-k KEYDEF` inside its option loop (sort.c:4514-4561), so that
/// error comes before any error this pass reaches later: an error of a later argument
/// is not what GNU prints. `pending` is such a KEYDEF's message, kept because it is
/// also a field name (the rows extension) and only describe()/run() know what the
/// edge carries.
fn keydef_wins(pending: &Option<String>, e: UsageError) -> UsageError {
    match pending {
        Some(m) => UsageError::fatal(m.clone(), 2),
        _ => e,
    }
}

pub fn parse(_m: &clap::ArgMatches, ctx: &ParseCtx) -> Result<SortArgs, UsageError> {
    let posixly_correct = ctx.env.contains_key(OsStr::new("POSIXLY_CORRECT"));
    let pv = ctx
        .env_str("_POSIX2_VERSION")
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(200809);
    let mut traditional_usage = !(200112..200809).contains(&pv);
    let utf8 = keys::is_utf8(&crate::cmp::effective_locale(
        &|k: &str| ctx.env_str(k),
        "LC_CTYPE",
    ));
    let q = |s: &str| keys::quote_l(s, utf8);
    let events = walk(&ctx.args, posixly_correct)?;
    // api-0.80 (04 §2): the core calls parse() again on the arguments before the one
    // where its getopt check failed (`ctx.options_cut`). GNU `sort` checks option
    // values inside its getopt loop (sort.c:4414…4662), so the loop below reports
    // them unchanged; the checks GNU makes after the loop are skipped (`skip_post_loop`),
    // and `Ok` lets the core print its own error.
    let skip_post_loop = ctx.options_cut;
    // A `-k KEYDEF` that is a field name (the rows extension, spec card §4.1) is the
    // one option value this loop cannot decide: parse() is not told whether the edge
    // carries rows. Its GNU error belongs at this argument's position, so it is kept
    // here and raised in place of anything this pass would report later — the cut
    // pass's core error, the post-loop checks, and any later option value error.
    // When nothing else is wrong the deferral stands, as `sort-unknown-key-field`
    // and `-k NAME` on rows need.
    let mut keydef: Option<String> = None;

    let mut gkey = Key::global();
    let mut keys: Vec<Key> = Vec::new();
    let mut files: Vec<OsString> = Vec::new();
    let mut check: Option<u8> = None;
    let mut merge = false;
    let mut stable = false;
    let mut unique = false;
    let mut debug = false;
    let mut eol = b'\n';
    let mut tab: Option<u8> = None;
    let mut outfile: Option<OsString> = None;
    let mut random_source: Option<OsString> = None;
    let mut files0_from: Option<OsString> = None;
    let mut buffer_bytes: Option<u64> = None;
    let mut buffer_percent: Option<u64> = None;
    let mut tmp_dirs: Vec<OsString> = Vec::new();
    let mut nmerge = NMERGE_DEFAULT;
    let mut nmerge_arg: Option<String> = None;
    let mut parallel: Option<usize> = None;

    for e in events {
        match e {
            Ev::BadOpt(c) => {
                return Err(keydef_wins(
                    &keydef,
                    UsageError::new(format!("invalid option -- '{}'", c)),
                ));
            }
            Ev::Operand(a) => files.push(a),
            Ev::Plus(a, minus) => {
                traditional_usage |= minus.is_some() && !posixly_correct;
                let key = if traditional_usage {
                    keys::parse_plus_pos(&bytes_of(&a)[1..])
                } else {
                    None
                };
                match key {
                    Some(mut k) => {
                        if let Some(m) = &minus {
                            // the `-POS2` is consumed by this `+POS1`, as GNU's case 1
                            // does (:4438, :4441), so its error is reported at this point
                            let bad = keys::parse_minus_pos(&mut k, &bytes_of(m)[1..], utf8).err();
                            if let Some(e) = bad {
                                return Err(keydef_wins(&keydef, UsageError::fatal(e, 2)));
                            }
                        }
                        k.traditional = true;
                        keys.push(k);
                    }
                    None => {
                        files.push(a);
                        // getopt sees the `-POS2` as options: `-2` is invalid
                        if let Some(m) = minus {
                            return Err(keydef_wins(
                                &keydef,
                                UsageError::new(format!(
                                    "invalid option -- '{}'",
                                    char::from(bytes_of(&m)[1])
                                )),
                            ));
                        }
                    }
                }
            }
            Ev::Opt(c, long, v) => match c {
                'b' | 'd' | 'f' | 'g' | 'h' | 'i' | 'M' | 'n' | 'r' | 'R' | 'V' => {
                    gkey.set_ordering(&[c as u8], Blanks::Both);
                }
                'c' | 'C' => {
                    let c = c as u8;
                    if check.is_some_and(|x| x != c) {
                        return Err(keydef_wins(&keydef, incompatible("cC")));
                    }
                    check = Some(c);
                }
                'k' => {
                    let spec = v.unwrap_or_default();
                    match keys::parse_keydef(bytes_of(&spec), utf8) {
                        Err(m) => return Err(keydef_wins(&keydef, UsageError::fatal(m, 2))),
                        Ok(key) if key.field.is_some() => {
                            // GNU's check for this KEYDEF is in the loop (parse_field_count
                            // :4518, "invalid number at field start"): keep its error at
                            // this argument's own position; describe()/run() decide.
                            if keydef.is_none() {
                                keydef = Some(keys::field_start_error(bytes_of(&spec), utf8));
                            }
                            keys.push(key);
                        }
                        Ok(key) => keys.push(key),
                    }
                }
                'm' => merge = true,
                'o' => {
                    let v = v.unwrap_or_default();
                    if outfile.as_ref().is_some_and(|o| *o != v) {
                        return Err(keydef_wins(
                            &keydef,
                            UsageError::fatal("multiple output files specified", 2),
                        ));
                    }
                    outfile = Some(v);
                }
                's' => stable = true,
                'S' => {
                    let s = lossy(&v.unwrap_or_default());
                    let name = if long { "--buffer-size" } else { "-S" };
                    let sz = match parse_sort_size(&s) {
                        Err(e) => return Err(keydef_wins(&keydef, strtol_fatal(e, name, &s))),
                        Ok(sz) => sz,
                    };
                    match sz {
                        Size::Bytes(n) => buffer_bytes = Some(buffer_bytes.map_or(n, |b| b.max(n))),
                        Size::Percent(p) => {
                            buffer_percent = Some(buffer_percent.map_or(p, |q| q.max(p)))
                        }
                    }
                }
                't' => {
                    let v = v.unwrap_or_default();
                    let newtab = match bytes_of(&v) {
                        [] => return Err(keydef_wins(&keydef, UsageError::fatal("empty tab", 2))),
                        [c] => *c,
                        b"\\0" => 0,
                        _ => {
                            return Err(keydef_wins(
                                &keydef,
                                UsageError::fatal(
                                    format!("multi-character tab {}", q(&lossy(&v))),
                                    2,
                                ),
                            ));
                        }
                    };
                    if tab.is_some_and(|t| t != newtab) {
                        return Err(keydef_wins(
                            &keydef,
                            UsageError::fatal("incompatible tabs", 2),
                        ));
                    }
                    tab = Some(newtab);
                }
                'T' => tmp_dirs.push(v.unwrap_or_default()),
                'u' => unique = true,
                'z' => eol = 0,
                _ => {} // -y: accepted and ignored
            },
            Ev::Long(name, v) => match name {
                "check" => {
                    let c = match v {
                        None => b'c',
                        Some(w) => {
                            let w = lossy(&w);
                            match argmatch(&w, CHECK_WORDS) {
                                Err(amb) => {
                                    return Err(keydef_wins(
                                        &keydef,
                                        argmatch_error("--check", &w, amb, CHECK_WORDS, utf8),
                                    ));
                                }
                                Ok(c) => c,
                            }
                        }
                    };
                    if check.is_some_and(|x| x != c) {
                        return Err(keydef_wins(&keydef, incompatible("cC")));
                    }
                    check = Some(c);
                }
                "compress-program" => {
                    return Err(keydef_wins(
                        &keydef,
                        UsageError::unsupported("--compress-program"),
                    ));
                }
                "debug" => debug = true,
                "files0-from" => files0_from = v,
                "random-source" => {
                    let v = v.unwrap_or_default();
                    if random_source.as_ref().is_some_and(|o| *o != v) {
                        return Err(keydef_wins(
                            &keydef,
                            UsageError::fatal("multiple random sources specified", 2),
                        ));
                    }
                    random_source = Some(v);
                }
                "sort" => {
                    let w = lossy(&v.unwrap_or_default());
                    let c = match argmatch(&w, SORT_WORDS) {
                        Err(amb) => {
                            return Err(keydef_wins(
                                &keydef,
                                argmatch_error("--sort", &w, amb, SORT_WORDS, utf8),
                            ));
                        }
                        Ok(c) => c,
                    };
                    gkey.set_ordering(&[c], Blanks::Both);
                }
                "batch-size" => {
                    let s = lossy(&v.unwrap_or_default());
                    match plain_u64(&s) {
                        Ok(n) if n < 2 => {
                            return Err(keydef_wins(
                                &keydef,
                                UsageError::fatal(
                                    format!(
                                        "invalid --batch-size argument {}\n\
                                         sort: minimum --batch-size argument is {}",
                                        q(&s),
                                        q("2")
                                    ),
                                    2,
                                ),
                            ));
                        }
                        Ok(n) if n <= NMERGE_MAX as u64 => {
                            nmerge = n as usize;
                            nmerge_arg = Some(s.clone());
                        }
                        Ok(_) | Err(NumErr::Overflow) => {
                            return Err(keydef_wins(
                                &keydef,
                                UsageError::fatal(
                                    format!(
                                        "--batch-size argument {} too large\n\
                                         sort: maximum --batch-size argument with current rlimit is {NMERGE_MAX}",
                                        q(&s)
                                    ),
                                    2,
                                ),
                            ));
                        }
                        Err(e) => {
                            return Err(keydef_wins(&keydef, strtol_fatal(e, "--batch-size", &s)));
                        }
                    }
                }
                "parallel" => {
                    let s = lossy(&v.unwrap_or_default());
                    match plain_u64(&s) {
                        Ok(0) => {
                            return Err(keydef_wins(
                                &keydef,
                                UsageError::fatal("number in parallel must be nonzero", 2),
                            ));
                        }
                        Ok(n) => parallel = Some(usize::try_from(n).unwrap_or(usize::MAX)),
                        Err(NumErr::Overflow) => parallel = Some(usize::MAX),
                        Err(e) => {
                            return Err(keydef_wins(&keydef, strtol_fatal(e, "--parallel", &s)));
                        }
                    }
                }
                _ => {}
            },
        }
    }

    // On the cut pass the core's getopt error is the next thing GNU would report, and
    // this `-k` is earlier than it, so this error is what GNU prints.
    if skip_post_loop && let Some(m) = &keydef {
        return Err(UsageError::fatal(m.clone(), 2));
    }

    // --files0-from with operands is a usage error, reported before the list is read
    // (GNU sort.c:4663, after the getopt loop)
    if files0_from.is_some()
        && !skip_post_loop
        && let Some(f) = files.first()
    {
        return Err(keydef_wins(
            &keydef,
            UsageError::new(format!(
                "extra operand {}\nfile operands cannot be combined with --files0-from",
                quote_name(f, QuoteStyle::ShellEscapeAlways)
            ))
            .with_code(2),
        ));
    }

    // inheritance of the global options by keys that have none of their own
    let mut need_random = false;
    for key in &mut keys {
        if key.is_default() && !key.reverse {
            key.inherit(&gkey);
        }
        need_random |= key.random;
    }
    let mut gkey_only = false;
    if keys.is_empty() && !gkey.is_default() {
        gkey_only = true;
        keys.push(gkey.clone());
        need_random |= gkey.random;
    }

    // the checks GNU makes after reading --files0-from, all after its getopt loop:
    // check_ordering_compatibility (sort.c:4134, called at :4740), --debug vs -c/-o
    // (:4744-4748), `-c` extra operand (:4797) and `-c` with `-o` (:4804). With
    // `options_cut` the core's getopt error comes first, so none of these is raised.
    let mut later: Option<String> = None;
    if !skip_post_loop {
        if let Some(bad) = keys.iter().find(|k| k.incompatible()) {
            let mut b = bad.clone();
            b.skipsblanks = false;
            b.skipeblanks = false;
            b.reverse = false;
            later = Some(format!("options '-{}' are incompatible", b.opts()));
        }
        if later.is_none() && debug && (check.is_some() || outfile.is_some()) {
            let c = check.map_or('o', char::from);
            later = Some(format!("options '-{c} --debug' are incompatible"));
        }
        if later.is_none()
            && let Some(c) = check
        {
            if files0_from.is_none() && files.len() > 1 {
                later = Some(format!(
                    "extra operand {} not allowed with -{}",
                    quote_name(&files[1], QuoteStyle::ShellEscapeAlways),
                    char::from(c),
                ));
            } else if outfile.is_some() {
                later = Some(format!("options '-{}o' are incompatible", char::from(c)));
            }
        }
    }
    // A pending `-k KEYDEF` error is inside the loop, so it comes before all of them.
    if later.is_some()
        && let Some(m) = &keydef
    {
        return Err(UsageError::fatal(m.clone(), 2));
    }
    let deferred = match later {
        Some(m) if files0_from.is_none() => return Err(UsageError::fatal(m, 2)),
        other => other,
    };

    Ok(SortArgs {
        files,
        files0_from,
        reverse: gkey.reverse,
        keys,
        gkey,
        gkey_only,
        stable,
        unique,
        merge,
        check: check.map(|c| {
            if c == b'C' {
                Check::Quiet
            } else {
                Check::Diagnose
            }
        }),
        outfile,
        tab,
        eol,
        buffer_bytes,
        buffer_percent,
        tmp_dirs,
        nmerge,
        nmerge_arg,
        random_source,
        need_random,
        debug,
        parallel,
        deferred,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn p(argv: &[&str]) -> Result<SortArgs, UsageError> {
        let args: Vec<OsString> = argv.iter().map(OsString::from).collect();
        let m = command()
            .try_get_matches_from(std::iter::once(OsString::from("sort")).chain(args.clone()))
            .map_err(|e| UsageError::new(e.to_string()))?;
        let mut env = std::collections::BTreeMap::new();
        env.insert(OsString::from("LC_ALL"), OsString::from("C.UTF-8"));
        let ctx = ParseCtx {
            args,
            env,
            ..ParseCtx::default()
        };
        parse(&m, &ctx)
    }

    /// api-0.80: the core's second pass — `parse()` on the arguments before the one
    /// whose getopt check failed, with `options_cut` set (the failing argument itself
    /// is not in `args`).
    pub(crate) fn pc(argv: &[&str]) -> Result<SortArgs, UsageError> {
        let args: Vec<OsString> = argv.iter().map(OsString::from).collect();
        let m = command()
            .try_get_matches_from(std::iter::once(OsString::from("sort")).chain(args.clone()))
            .map_err(|e| UsageError::new(e.to_string()))?;
        let mut env = std::collections::BTreeMap::new();
        env.insert(OsString::from("LC_ALL"), OsString::from("C.UTF-8"));
        let ctx = ParseCtx {
            args,
            env,
            options_cut: true,
            ..ParseCtx::default()
        };
        parse(&m, &ctx)
    }

    fn msg(argv: &[&str]) -> String {
        p(argv).unwrap_err().message
    }

    #[test]
    fn defaults() {
        let a = p(&[]).unwrap();
        assert!(a.keys.is_empty() && a.files.is_empty());
        assert_eq!(a.eol, b'\n');
        assert_eq!(a.nmerge, 16);
        assert!(!a.reverse && !a.unique && !a.stable && a.check.is_none());
        assert!(!a.named_keys());
    }

    #[test]
    fn global_options_make_the_global_key() {
        let a = p(&["-nr"]).unwrap();
        assert!(a.gkey_only && a.reverse);
        assert!(a.keys[0].numeric && a.keys[0].reverse);
        let a = p(&["-r"]).unwrap();
        assert!(
            a.keys.is_empty() && a.reverse,
            "-r alone is the last resort only"
        );
        for (f, want) in [
            ("-b", "b"),
            ("-d", "d"),
            ("-f", "f"),
            ("-g", "g"),
            ("-h", "h"),
            ("-i", "i"),
            ("-M", "M"),
            ("-n", "n"),
            ("-R", "R"),
            ("-V", "V"),
            ("--sort=numeric", "n"),
            ("--sort=h", "h"),
            ("--sort", "month"),
            ("--ignore-case", "f"),
            ("--ignore-leading-blanks", "b"),
            ("--dictionary-order", "d"),
            ("--general-numeric-sort", "g"),
            ("--ignore-nonprinting", "i"),
            ("--month-sort", "M"),
            ("--numeric-sort", "n"),
            ("--human-numeric-sort", "h"),
            ("--version-sort", "V"),
            ("--random-sort", "R"),
            ("--num", "n"),
        ] {
            let want = if f == "--sort" { "M" } else { want };
            let args: Vec<&str> = if f == "--sort" {
                vec![f, "month"]
            } else {
                vec![f]
            };
            assert_eq!(p(&args).unwrap().keys[0].opts(), want, "{f}");
        }
    }

    #[test]
    fn keys_inherit_global_options_unless_they_have_their_own() {
        let a = p(&["-n", "-k2", "-k3r", "-k", "1,1M"]).unwrap();
        assert!(a.keys[0].numeric);
        assert!(!a.keys[1].numeric && a.keys[1].reverse);
        assert!(a.keys[2].month && !a.keys[2].numeric);
        let a = p(&["--key=2,2", "-r"]).unwrap();
        assert!(a.keys[0].reverse && a.reverse);
        let a = p(&["-k", "size"]).unwrap();
        assert!(a.named_keys());
    }

    #[test]
    fn flags_and_values() {
        let a = p(&[
            "-s", "-u", "-m", "-z", "-t", ",", "-o", "out", "-T", "/x", "-T", "/y", "a", "b",
        ])
        .unwrap();
        assert!(a.stable && a.unique && a.merge && a.eol == 0);
        assert_eq!(a.tab, Some(b','));
        assert_eq!(a.outfile.as_deref(), Some(OsStr::new("out")));
        assert_eq!(a.tmp_dirs.len(), 2);
        assert_eq!(a.files, ["a", "b"]);
        assert_eq!(p(&["-t", "\\0"]).unwrap().tab, Some(0));
        assert_eq!(p(&["-t:"]).unwrap().tab, Some(b':'));
        assert_eq!(p(&["-t="]).unwrap().tab, Some(b'='));
        assert_eq!(p(&["--field-separator=;"]).unwrap().tab, Some(b';'));
        assert_eq!(p(&["--field-sep", "x"]).unwrap().tab, Some(b'x'));
        assert_eq!(
            p(&["-ofile"]).unwrap().outfile.as_deref(),
            Some(OsStr::new("file"))
        );
        assert_eq!(
            p(&["--output", "-"]).unwrap().outfile.as_deref(),
            Some(OsStr::new("-"))
        );
        assert_eq!(p(&["-c"]).unwrap().check, Some(Check::Diagnose));
        assert_eq!(p(&["-C"]).unwrap().check, Some(Check::Quiet));
        assert_eq!(p(&["--check=quiet"]).unwrap().check, Some(Check::Quiet));
        assert_eq!(p(&["--check=s"]).unwrap().check, Some(Check::Quiet));
        assert_eq!(p(&["--check"]).unwrap().check, Some(Check::Diagnose));
        assert_eq!(p(&["--check=diag"]).unwrap().check, Some(Check::Diagnose));
        assert!(p(&["--debug"]).unwrap().debug);
        assert_eq!(p(&["--parallel=4"]).unwrap().parallel, Some(4));
        assert_eq!(
            p(&["--parallel", "99999999999999999999999"])
                .unwrap()
                .parallel,
            Some(usize::MAX)
        );
        assert_eq!(p(&["--batch-size=3"]).unwrap().nmerge, 3);
        assert_eq!(
            p(&["--random-source=r", "-R"])
                .unwrap()
                .random_source
                .as_deref(),
            Some(OsStr::new("r"))
        );
        assert!(p(&["-R"]).unwrap().need_random);
        assert!(p(&["-k1R"]).unwrap().need_random);
        assert_eq!(
            p(&["--files0-from=f"]).unwrap().files0_from.as_deref(),
            Some(OsStr::new("f"))
        );
        assert_eq!(p(&["--", "-n"]).unwrap().files, ["-n"]);
        assert_eq!(p(&["-y", "foo"]).unwrap().files, ["foo"]);
        assert_eq!(p(&["-y", "12"]).unwrap().files, Vec::<OsString>::new());
        assert_eq!(p(&["-y0", "x"]).unwrap().files, ["x"]);
        assert_eq!(p(&["-T", "d", "-T", "e"]).unwrap().tmp_dirs, ["d", "e"]);
        assert_eq!(p(&["-nrk", "2"]).unwrap().keys[0].sword, 1);
        assert_eq!(p(&["-k2", "a", "-r"]).unwrap().files, ["a"]);
    }

    #[test]
    fn posixly_correct_stops_at_the_first_operand() {
        let args: Vec<OsString> = ["a", "-r"].iter().map(OsString::from).collect();
        let m = command().try_get_matches_from(["sort", "a", "-r"]).unwrap();
        let mut env = std::collections::BTreeMap::new();
        env.insert(OsString::from("POSIXLY_CORRECT"), OsString::from("1"));
        let a = parse(
            &m,
            &ParseCtx {
                args,
                env,
                ..ParseCtx::default()
            },
        )
        .unwrap();
        assert_eq!(a.files, ["a", "-r"]);
    }

    #[test]
    fn buffer_sizes() {
        let b = |s: &str| {
            let a = p(&["-S", s]).unwrap();
            (a.buffer_bytes, a.buffer_percent)
        };
        assert_eq!(b("1"), (Some(1024), None));
        assert_eq!(b("1b"), (Some(1), None));
        assert_eq!(b("2K"), (Some(2048), None));
        assert_eq!(b("1M"), (Some(1 << 20), None));
        assert_eq!(b("1g"), (Some(1 << 30), None));
        assert_eq!(b("10%"), (None, Some(10)));
        assert_eq!(b("K"), (Some(1024), None));
        let a = p(&["-S", "1M", "-S", "2K"]).unwrap();
        assert_eq!(a.buffer_bytes, Some(1 << 20));
        assert_eq!(msg(&["-S", "x"]), "invalid -S argument 'x'");
        assert_eq!(msg(&["-S", "b"]), "invalid -S argument 'b'");
        assert_eq!(msg(&["-S", "1y"]), "invalid suffix in -S argument '1y'");
        assert_eq!(msg(&["-S", "1Y"]), "-S argument '1Y' too large");
        assert_eq!(
            msg(&["-S", "99999999999999999999"]),
            "-S argument '99999999999999999999' too large"
        );
        assert_eq!(
            msg(&["--buffer-size=1q"]),
            "invalid suffix in --buffer-size argument '1q'"
        );
        assert_eq!(
            msg(&["--buf", "1q"]),
            "invalid suffix in --buffer-size argument '1q'"
        );
        assert_eq!(msg(&["-S", "1KB"]), "invalid suffix in -S argument '1KB'");
        assert_eq!(msg(&["-S", "KK"]), "invalid suffix in -S argument 'KK'");
        // xstrtol.c keeps scanning after the number overflows (:117) and OR-es an
        // invalid suffix character onto it (:138, :242): the suffix kind wins for the
        // message, as xstrtol-error.c:66-69 does.
        assert_eq!(
            msg(&["-S", "99999999999999999999999x"]),
            "invalid suffix in -S argument '99999999999999999999999x'"
        );
        assert_eq!(msg(&["-S", "1Qb"]), "invalid suffix in -S argument '1Qb'");
        assert_eq!(
            msg(&["-S", "99999999999999999999999b"]),
            "invalid suffix in -S argument '99999999999999999999999b'"
        );
        assert_eq!(
            msg(&["-S", "10000000000000000000000%"]),
            "invalid suffix in -S argument '10000000000000000000000%'"
        );
        // a valid single suffix character with an overflowing number stays "too large"
        assert_eq!(
            msg(&["-S", "99999999999999999999999K"]),
            "-S argument '99999999999999999999999K' too large"
        );
    }

    #[test]
    fn usage_errors_match_gnu() {
        assert_eq!(
            msg(&["-k0"]),
            "field number is zero: invalid field specification ‘0’"
        );
        assert_eq!(msg(&["-t", ""]), "empty tab");
        assert_eq!(msg(&["-t", "ab"]), "multi-character tab ‘ab’");
        assert_eq!(msg(&["-t", "a", "-t", "b"]), "incompatible tabs");
        assert!(p(&["-t", "a", "-t", "a"]).is_ok());
        assert_eq!(
            msg(&["-o", "a", "-o", "b"]),
            "multiple output files specified"
        );
        assert!(p(&["-o", "a", "-o", "a"]).is_ok());
        assert_eq!(
            msg(&["--random-source=a", "--random-source=b"]),
            "multiple random sources specified"
        );
        assert_eq!(msg(&["-gn"]), "options '-gn' are incompatible");
        assert_eq!(msg(&["-d", "-n"]), "options '-dn' are incompatible");
        assert_eq!(msg(&["-R", "-n"]), "options '-nR' are incompatible");
        assert_eq!(msg(&["-i", "-M"]), "options '-iM' are incompatible");
        assert_eq!(msg(&["-k1,1dnr"]), "options '-dn' are incompatible");
        assert_eq!(msg(&["-c", "-C"]), "options '-cC' are incompatible");
        assert_eq!(
            msg(&["-c", "--check=quiet"]),
            "options '-cC' are incompatible"
        );
        assert_eq!(msg(&["-c", "-o", "x"]), "options '-co' are incompatible");
        assert_eq!(
            msg(&["--debug", "-o", "x"]),
            "options '-o --debug' are incompatible"
        );
        assert_eq!(
            msg(&["--debug", "-C"]),
            "options '-C --debug' are incompatible"
        );
        assert_eq!(
            msg(&["-c", "a", "b c"]),
            "extra operand 'b c' not allowed with -c"
        );
        assert_eq!(
            msg(&["--batch-size=1"]),
            "invalid --batch-size argument ‘1’\nsort: minimum --batch-size argument is ‘2’"
        );
        assert_eq!(
            msg(&["--batch-size=x"]),
            "invalid --batch-size argument 'x'"
        );
        // `xstrtoumax (s, nullptr, 10, &n, "")` (specify_nmerge sort.c:1330,
        // specify_nthreads :1445): no suffix is valid, so digits followed by anything
        // else is the suffix kind, and so is an overflow with a suffix left over.
        assert_eq!(
            msg(&["--batch-size", "1K"]),
            "invalid suffix in --batch-size argument '1K'"
        );
        assert_eq!(
            msg(&["--parallel", "1.0"]),
            "invalid suffix in --parallel argument '1.0'"
        );
        assert_eq!(
            msg(&["--parallel", "99999999999999999999999K"]),
            "invalid suffix in --parallel argument '99999999999999999999999K'"
        );
        assert_eq!(
            msg(&["--batch-size", "1 2"]),
            "invalid suffix in --batch-size argument '1 2'"
        );
        assert!(
            msg(&["--batch-size=99999999"])
                .starts_with("--batch-size argument ‘99999999’ too large\n")
        );
        assert_eq!(msg(&["--parallel=0"]), "number in parallel must be nonzero");
        assert_eq!(msg(&["--parallel=x"]), "invalid --parallel argument 'x'");
        assert_eq!(msg(&["--parallel=-1"]), "invalid --parallel argument '-1'");
        let e = p(&["--sort=foo"]).unwrap_err();
        assert_eq!(e.code, Some(1));
        assert!(e.message.starts_with(
            "invalid argument ‘foo’ for ‘--sort’\nValid arguments are:\n  - ‘general-numeric’"
        ));
        let e = p(&["--sort="]).unwrap_err();
        assert!(e.message.starts_with("ambiguous argument ‘’ for ‘--sort’"));
        let e = p(&["--check=foo"]).unwrap_err();
        assert!(
            e.message
                .ends_with("  - ‘quiet’, ‘silent’\n  - ‘diagnose-first’")
        );
        let e = p(&["--files0-from=x", "a"]).unwrap_err();
        assert_eq!(
            e.message,
            "extra operand 'a'\nfile operands cannot be combined with --files0-from"
        );
        assert!(e.hint);
        assert_eq!(msg(&["-5"]), "invalid option -- '5'");
        assert_eq!(msg(&["-n5"]), "invalid option -- '5'");
        assert_eq!(
            p(&["--compress-program=gzip"]).unwrap_err().message,
            "option '--compress-program' is not supported by gvnix yet"
        );
    }

    #[test]
    fn errors_after_files0_from_are_deferred() {
        let a = p(&["--files0-from=f", "-gn"]).unwrap();
        assert_eq!(
            a.deferred.as_deref(),
            Some("options '-gn' are incompatible")
        );
    }

    #[test]
    fn options_cut_reports_in_loop_value_errors() {
        // In-loop checks (GNU sort.c: the `-k` case at 4514-4561, `-c`/`-C` at 4493-4496):
        // the cut pass reports them, as GNU's option loop does, with GNU's exit code
        // and no Try line; the normal path (options_cut false) is unchanged.
        let e = pc(&["-k", "0"]).expect_err("-k 0 <a later failing option>");
        assert_eq!(
            e.message,
            "field number is zero: invalid field specification ‘0’"
        );
        assert_eq!(e.code, Some(2));
        assert!(
            !e.hint,
            "GNU prints no Try line here (badfieldspec → error(SORT_FAILURE))"
        );
        assert_eq!(
            pc(&["-c", "-C"])
                .expect_err("-c -C <a later failing option>")
                .message,
            "options '-cC' are incompatible"
        );
        assert_eq!(
            p(&["-k", "0"]).expect_err("also without a cut").message,
            e.message
        );
    }

    #[test]
    fn options_cut_skips_post_loop_checks() {
        // Post-loop checks (sort.c: check_ordering_compatibility 4134 called at 4740,
        // files0-from operand conflict 4663, `-c` extra operand 4797, `-c`+`-o` 4804,
        // --debug conflicts 4744): with a cut the core's getopt error comes first,
        // so parse() answers Ok; without one, nothing changes.
        assert!(
            pc(&["-n", "-M"]).is_ok(),
            "ordering conflict: GNU checks after the loop"
        );
        assert!(pc(&["--files0-from", "l", "a"]).is_ok());
        assert!(pc(&["-c", "a", "b"]).is_ok());
        assert!(pc(&["--debug", "-o", "x"]).is_ok());
        assert!(pc(&["-k", "1,1dn"]).is_ok());
        assert_eq!(
            p(&["-n", "-M"]).expect_err("no cut: unchanged").message,
            "options '-Mn' are incompatible"
        );
        assert_eq!(
            p(&["-c", "-o", "x"])
                .expect_err("no cut: unchanged")
                .message,
            "options '-co' are incompatible"
        );
    }

    #[test]
    fn a_field_name_keydef_error_keeps_its_position() {
        // GNU parses every KEYDEF inside its option loop (sort.c:4514-4561, parse_field_count
        // :4518), so the error for `-k NAME` comes before any later option's error, before
        // every post-loop check, and before the core's getopt error of a later argument.
        // It is this applet's rows extension (spec card §4.1) that keeps the KEYDEF
        // acceptable, so the message is raised in place of anything reported later - and
        // only then: with nothing else wrong `-k size` stays parseable (describe/run).
        let named = |s: &str| keys::field_start_error(s.as_bytes(), true);
        let expect_named = |argv: Vec<&str>, name: &str| {
            let r = p(&argv);
            assert!(r.is_err(), "expected this -k error: {}", argv.join(" "));
            let e = r.unwrap_err();
            assert_eq!(e.message, named(name), "{}", argv.join(" "));
            assert_eq!(e.code, Some(2), "{}", argv.join(" "));
        };
        expect_named(["-k", "nope", "--sort=x", "h", "in"].to_vec(), "nope"); // a later option
        expect_named(["-k", "in", "-k", "-s"].to_vec(), "in"); // a later -k of its own
        expect_named(["-k", "size", "-t", "ab"].to_vec(), "size"); // a later -t
        expect_named(["1", "", "-C", "-k", "g"].to_vec(), "g"); // -c extra operand: :4797
        expect_named(["--files0-from", "f", "-k", "x", "a"].to_vec(), "x"); // :4663
        expect_named(["--files0-from", "f", "-k", "x", "-gn"].to_vec(), "x"); // deferred
        // the cut pass: the core's getopt error is at a later argument than this -k
        let e = pc(&["-k", "in"]).expect_err("-k in <a later getopt error>");
        assert_eq!(e.message, named("in"));
        assert_eq!(e.code, Some(2));
        assert!(!e.hint, "no Try line (badfieldspec -> error(SORT_FAILURE))");
        // an error of an earlier argument still wins: -k 0 (sort.c:4523) precedes -k x
        assert_eq!(
            p(&["-k", "0", "-k", "x"]).expect_err("-k 0 first").message,
            "field number is zero: invalid field specification ‘0’"
        );
        // nothing else is wrong: the KEYDEF stays deferred to describe()/run()
        assert!(p(&["-k", "size"]).expect("-k size alone").named_keys());
        assert!(
            p(&["-k", "size", "-o", "x"]).is_ok(),
            "no other error: still parseable"
        );
        // on the cut pass there is a later getopt error, so this one is the answer
        assert_eq!(
            pc(&["-k", "size", "-o", "x"]).expect_err("cut").message,
            named("size")
        );
    }

    #[test]
    fn obsolete_plus_pos_keys() {
        let a = p(&["+1"]).unwrap();
        assert_eq!(a.keys.len(), 1);
        assert!(a.keys[0].traditional && a.files.is_empty());
        assert_eq!(a.keys[0].sword, 1);
        let a = p(&["+1", "-2"]).unwrap();
        assert_eq!((a.keys[0].sword, a.keys[0].eword), (1, 1));
        let a = p(&["+1x"]).unwrap();
        assert!(a.keys.is_empty() && a.files == ["+1x"]);
        let a = p(&["-k3", "+1", "f"]).unwrap();
        assert_eq!(a.keys[0].sword, 2);
        assert_eq!(a.keys[1].sword, 1);
        assert_eq!(a.files, ["f"]);
        assert_eq!(p(&["--", "+1"]).unwrap().files, ["+1"]);
        assert_eq!(msg(&["+x", "-2"]), "invalid option -- '2'");
        assert!(p(&["+1", "-2b"]).unwrap().keys[0].skipeblanks);
    }
}
