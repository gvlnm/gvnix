use gvnix_applet_api::getopt::{LongMatch, OptTable, ValueKind};
use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2), exactly as GNU's `touch` spells them:
//
//   -a                       change only the access time          (touch.c:280-282)
//   -m                       change only the modification time    (touch.c:300-302)
//   -c, --no-create          do not create any files              (touch.c:288-290)
//   -d, --date=STRING        parse STRING, use it as the time    (touch.c:291-293)
//   -t STAMP                 [[CC]YY]MMDDhhmm[.ss]              (touch.c:309-318)
//   -r, --reference=FILE     use this file's times              (touch.c:304-307)
//   -h, --no-dereference     affect a symbolic link itself      (touch.c:296-298)
//   --time=WORD              access/atime/use, modify/mtime     (touch.c:320-322)
//   -f                       (ignored)                             (touch.c:296)
//
// GNU's optstring is `"acd:fhmr:t:"` (`touch.c:277`): there is no `+`, so options and
// operands permute, and every value is required — glibc takes the next word as the value
// of `-d`/`-r`/`-t` whatever it looks like (measured: `touch -t -5 f` reads `-5` as the
// STAMP). Long options are declared in GNU's `longopts` order (`touch.c:82-92`) because
// the core lists glibc's ambiguity candidates in declaration order (04 §2); measured:
// `touch --n f` → `option '--n' is ambiguous; possibilities: '--no-create'
// '--no-dereference'`.
//
// Values are not read from clap. Like `applets/head/src/args.rs:243` (`scan`), the
// options are replayed over `ctx.args` below in the order glibc's loop reaches them,
// because the reference checks two option values *inside* that loop — `-t` at
// `touch.c:309-318` (`posixtime`, then `error (EXIT_FAILURE, 0, …)`: no "Try" line,
// status 1) and `--time` at `touch.c:320-322` (`XARGMATCH`, which does print one) —
// and neither message nor exit status is clap's. That is what `OPTIONS_IN_ORDER`
// (`lib.rs`) and `ctx.options_cut` (04 §2, api-0.80) are for; the split, with the
// GNU lines, is recorded in NOTES.md.

/// `change_times`' bitmasks (`touch.c:27-28`).
const CH_ATIME: u8 = 1;
const CH_MTIME: u8 = 2;

#[derive(Clone, Debug)]
pub struct TouchArgs {
    /// Which times to change, ORed as GNU's `change_times` is; zero means both
    /// (`touch.c:455-458`).
    pub change: u8,
    pub no_create: bool,
    pub no_deref: bool,
    /// `-r FILE`, the file whose times are taken. Its value comes from clap, which gives
    /// the bytes as an `OsString`; glibc's last value and clap's are the same one
    /// (`args_override_self`).
    pub reference: Option<OsString>,
    /// `-d STRING`, as the bytes typed: a value need not be UTF-8, and the reference
    /// reads it as bytes too.
    pub date: Option<Vec<u8>>,
    /// `-t STAMP`, parsed but not resolved: its grammar and its calendar are both checked
    /// in the loop, year from the clock included, as `posixtime` does
    /// (`lib/posixtm.c:69-78`, `:168-208`); the instant itself is computed where the times
    /// are set (`run::resolve_times`), from `now` below.
    pub stamp: Option<Stamp>,
    /// The clock of this run, read once by `parse()` (`ParseCtx::now()`, api-0.95), and
    /// the only clock a run of `touch` reads: `run()` takes the base for a relative `-d`,
    /// the year of a year-less `-t` and the value a `-d now` result is compared against
    /// from this field, never from a reading of its own.
    ///
    /// That is what the reference does. In the same `main` that ran the option loop
    /// (`touch.c:277-331`, where `-t`'s `posixtime` answered from the clock at `:310-314`),
    /// the `-d` branch takes `struct timespec now = current_timespec ()` once and passes that
    /// one value as the base of `date_relative` (`:366-368`) and as the value the parsed
    /// result is compared against to recognise `-d now` (`:369-386`) — all of it before the
    /// operand is counted (`:428-431`) and before any file is touched. Read twice, a run that
    /// crossed a second's edge between them could refuse a date in the loop and store a
    /// different instant, or take `-d now` for a date that merely happened to name the
    /// previous one.
    ///
    /// What is *not* taken from it is the "now" of a run with no time source: the reference
    /// sets `amtime_now`/`UTIME_NOW` there and lets the kernel supply the time
    /// (`touch.c:420-426`; card §7 pitfall 1, `run::Val::Now`).
    pub now: gnu::Timestamp,
    /// GNU's `date_set`, set by `-t` (`touch.c:316`); drives the conflict check at
    /// `touch.c:445-449`.
    pub date_set: bool,
    pub operands: Vec<OsString>,
}

/// The option ids are upstream's (`src/uu/touch/src/touch.rs`, `mod options`), except
/// `HELP`/`VERSION`, which the core treats as glibc's option-loop exit points (04 §2).
mod options {
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
    pub const ACCESS: &str = "access";
    pub const MODIFICATION: &str = "modification";
    pub const NO_CREATE: &str = "no-create";
    pub const NO_DEREF: &str = "no-dereference";
    pub const FORCE: &str = "force";
    pub const TIME: &str = "time";
    pub const DATE: &str = "date";
    pub const REFERENCE: &str = "reference";
    pub const TIMESTAMP: &str = "timestamp";
    pub const FILES: &str = "files";
}

/// The `--time` argument table, GNU's (`touch.c:95-104`): names in table order and
/// the bits each sets.
const TIME_ARGS: [(&str, u8); 5] = [
    ("atime", CH_ATIME),
    ("access", CH_ATIME),
    ("use", CH_ATIME),
    ("mtime", CH_MTIME),
    ("modify", CH_MTIME),
];

pub fn command() -> Command {
    use options::*;
    Command::new("touch")
        .version(<crate::Touch as AppletImpl>::META.version)
        .about("Change file access and modification times, creating files if needed. A FILE argument that does not exist is created empty, unless -c or -h is supplied. A FILE argument string of - is handled specially and causes touch to change the times of the file associated with standard output.")
        .override_usage("touch [OPTION]... FILE...")
        .after_help("Note that the -d and -t options accept different time-date formats. A FILE argument string of - refers to the file associated with standard output.")
        // GNU's optstring has `h` (`no-dereference`) and no `v`/`V`: `touch -h f` affects
        // the link itself, `touch -v f` is `invalid option -- 'v'` (measured). So clap's
        // automatic `-h`/`-V` are off and `--help`/`--version` keep only their long names,
        // as upstream's `uu_app()` also does (`disable_help_flag(true)`).
        .disable_help_flag(true)
        .disable_version_flag(true)
        // A repeated option is one option, as glibc's single variable is (`touch -c -c f`).
        .args_override_self(true)
        .infer_long_args(true)
        // GNU's `longopts` order (`touch.c:82-92`), help and version last.
        .arg(
            Arg::new(TIME)
                .long(TIME)
                .value_name("WORD")
                .action(ArgAction::Set)
                .value_parser(value_parser!(OsString))
                .help("change the specified time: WORD is access, atime, or use: equivalent to -a; WORD is modify or mtime: equivalent to -m"),
        )
        .arg(
            Arg::new(NO_CREATE)
                .short('c')
                .long(NO_CREATE)
                .action(ArgAction::SetTrue)
                .help("do not create any files"),
        )
        .arg(
            Arg::new(DATE)
                .short('d')
                .long(DATE)
                .value_name("STRING")
                .action(ArgAction::Set)
                .value_parser(value_parser!(OsString))
                // glibc takes the next word for a `required_argument` option, even a
                // hyphen-leading one (measured: `touch -d -5 f` reads the date `-5`).
                .allow_hyphen_values(true)
                .help("parse STRING and use it instead of current time"),
        )
        .arg(
            Arg::new(REFERENCE)
                .short('r')
                .long(REFERENCE)
                .value_name("FILE")
                .action(ArgAction::Set)
                .value_parser(value_parser!(OsString))
                .allow_hyphen_values(true)
                .help("use this file's times instead of current time"),
        )
        .arg(
            Arg::new(NO_DEREF)
                .short('h')
                .long(NO_DEREF)
                .action(ArgAction::SetTrue)
                .help("affect each symbolic link instead of any referenced file (useful only on systems that can change the timestamps of a symlink)"),
        )
        .arg(
            Arg::new(HELP)
                .long(HELP)
                .action(ArgAction::Help)
                .help("display this help and exit"),
        )
        .arg(
            Arg::new(VERSION)
                .long(VERSION)
                .action(ArgAction::Version)
                .help("output version information and exit"),
        )
        .arg(
            Arg::new(ACCESS)
                .short('a')
                .action(ArgAction::SetTrue)
                .help("change only the access time"),
        )
        .arg(
            Arg::new(TIMESTAMP)
                .short('t')
                .value_name("STAMP")
                .action(ArgAction::Set)
                .value_parser(value_parser!(OsString))
                .allow_hyphen_values(true)
                .help("use [[CC]YY]MMDDhhmm[.ss] instead of the current time"),
        )
        .arg(
            Arg::new(FORCE)
                .short('f')
                .action(ArgAction::SetTrue)
                .help("(ignored)"),
        )
        .arg(
            Arg::new(MODIFICATION)
                .short('m')
                .action(ArgAction::SetTrue)
                .help("change only the modification time"),
        )
        .arg(
            Arg::new(FILES)
                .action(ArgAction::Append)
                .num_args(0..)
                .value_parser(value_parser!(OsString)),
        )
}

// ------------------------------------------------------------------------------------------
// The reference's option loop, as a list of occurrences
// ------------------------------------------------------------------------------------------

/// One option occurrence: which option, and the bytes of the value it read. `-f` reads
/// nothing, as GNU's `case 'f': break;` does (`touch.c:296`); `-r`'s value is taken
/// from clap (see `TouchArgs.reference`), so that case carries none either.
#[derive(Clone, Debug)]
enum Opt {
    Access,
    Modification,
    NoCreate,
    Force,
    NoDeref,
    Reference,
    Date(Vec<u8>),
    Timestamp(Vec<u8>),
    /// `--time=WORD`, the only option with no short name (`touch.c:84`).
    Time(Vec<u8>),
    /// `--help`/`--version`: glibc's caller prints and exits, so the loop reads nothing
    /// after them.
    Ends,
}

/// The option a short letter or a long name stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Flag {
    Access,
    Modification,
    NoCreate,
    Force,
    NoDeref,
    Reference,
    Date,
    Timestamp,
    Time,
    Ends,
}

/// GNU's optstring letters (`touch.c:277`).
fn flag_of_short(c: char) -> Flag {
    match c {
        'a' => Flag::Access,
        'c' => Flag::NoCreate,
        'd' => Flag::Date,
        'f' => Flag::Force,
        'h' => Flag::NoDeref,
        'm' => Flag::Modification,
        'r' => Flag::Reference,
        't' => Flag::Timestamp,
        _ => Flag::Force,
    }
}

/// GNU's `longopts` names (`touch.c:82-92`).
fn flag_of_long(name: &str) -> Flag {
    match name {
        "time" => Flag::Time,
        "no-create" => Flag::NoCreate,
        "date" => Flag::Date,
        "reference" => Flag::Reference,
        "no-dereference" => Flag::NoDeref,
        "help" | "version" => Flag::Ends,
        _ => Flag::Force,
    }
}

/// An occurrence of `f`, with the value `v` for the options that read one.
fn value_of(f: Flag, v: &[u8]) -> Opt {
    match f {
        Flag::Date => Opt::Date(v.to_vec()),
        Flag::Timestamp => Opt::Timestamp(v.to_vec()),
        Flag::Time => Opt::Time(v.to_vec()),
        Flag::Reference => Opt::Reference,
        Flag::Access => Opt::Access,
        Flag::Modification => Opt::Modification,
        Flag::NoCreate => Opt::NoCreate,
        Flag::NoDeref => Opt::NoDeref,
        Flag::Force => Opt::Force,
        Flag::Ends => Opt::Ends,
    }
}

fn flag_opt(f: Flag) -> Opt {
    value_of(f, &[])
}

/// Walks `args` the way the reference's `getopt_long` does with GNU's optstring
/// (`touch.c:277`) and returns the option occurrences in the order the loop reaches
/// them. Operands are skipped: with no `+` in the optstring a word that is not an
/// option is passed over and searched again later; the operand list itself comes from
/// clap, which permutes the same way.
///
/// Which names exist, and whether one takes a value, is the core's `OptTable`, built
/// from `command()`, so the two views of the options cannot drift apart. A name the
/// table does not know is skipped: the core's getopt check (04 §2) rejects such an
/// argument before `parse()` runs, and at an `options_cut` nothing from the failing
/// argument on reaches `parse()`.
fn scan(args: &[OsString], table: &OptTable) -> Vec<Opt> {
    let mut out: Vec<Opt> = Vec::new();
    let n = args.len();
    // `ctx.args` carries no `argv[0]` (see the `ParseCtx` field docs): the first
    // element is the user's first argument, so the walk starts there.
    let mut i = 0;
    while i < n {
        let b = args[i].as_encoded_bytes();
        i += 1;
        if b == b"--" {
            // glibc's end of options: every later word is an operand.
            break;
        }
        if b.len() < 2 || !b.starts_with(b"-") {
            // `-` names a file called `-` (`touch.c:127`); anything else an operand.
            continue;
        }
        if b.starts_with(b"--") {
            let long = &b[2..];
            let eq = long.iter().position(|c| *c == b'=');
            let name: &[u8] = match eq {
                Some(p) => &long[..p],
                None => long,
            };
            let key = String::from_utf8_lossy(name); // lint: allow(lossy) option names are ASCII
            let (full, kind) = match table.lookup_long(&key) {
                LongMatch::Found(full, kind) => (full, kind),
                LongMatch::Ambiguous(_) | LongMatch::None => continue,
            };
            let f = flag_of_long(&full);
            if f == Flag::Ends {
                out.push(Opt::Ends);
                return out;
            }
            if kind == ValueKind::None {
                out.push(flag_opt(f));
                continue;
            }
            let value: &[u8] = match eq {
                Some(p) => &long[(p + 1)..],
                None => {
                    if i >= n {
                        // No word left to read as the value: the core's check says so.
                        continue;
                    }
                    let v = args[i].as_encoded_bytes();
                    i += 1;
                    v
                }
            };
            out.push(value_of(f, value));
            continue;
        }
        // A cluster of short options: `-amc`, `-tSTAMP`, `-dSTRING`; the value of `t:`,
        // `d:` and `r:` is the rest of the cluster, else the next word (glibc).
        let mut k = 1;
        while k < b.len() {
            let byte = b[k];
            k += 1;
            if byte > 0x7f {
                // Not an option letter: the core's check rejects the argument.
                break;
            }
            let c: char = match char::from_u32(u32::from(byte)) {
                Some(c) => c,
                None => break,
            };
            let f = flag_of_short(c);
            match table.short(c) {
                None | Some(ValueKind::None) => out.push(flag_opt(f)),
                Some(ValueKind::Required) | Some(ValueKind::Optional) => {
                    let rest = &b[k..];
                    if !rest.is_empty() {
                        out.push(value_of(f, rest));
                        break;
                    }
                    if i >= n {
                        // No word to take; the core's check says so.
                        break;
                    }
                    out.push(value_of(f, args[i].as_encoded_bytes()));
                    i += 1;
                    break;
                }
            }
        }
    }
    out
}

// ------------------------------------------------------------------------------------------
// `-t STAMP`: gnulib's `posixtime`, PDS_LEADING_YEAR | PDS_CENTURY | PDS_SECONDS
// (`touch.c:310`)
// ------------------------------------------------------------------------------------------

/// A `-t` stamp as `lib/posixtm.c:83-166` reads it: the digit pairs, and the year
/// exactly as it was written. Its meaning needs the run's clock (no year written,
/// `lib/posixtm.c:69-78`) or the local zone, neither of which `parse()` has, so the
/// calendar round-trip (`:168-208`) is done by `resolve()`, which `run()` calls.
#[derive(Clone, Debug)]
pub struct Stamp {
    mon: u8,
    day: u8,
    hour: u8,
    min: u8,
    /// Seconds, from `[.ss]` (`lib/posixtm.c:153-161`); a 60 is kept and resolved later.
    sec: u8,
    /// How many of the leading pairs are the year: 0 (the run's current one), 1 (two
    /// digits) or 2 (century and year).
    year_pairs: u8,
    /// The year pairs themselves, most significant pair first.
    y0: u8,
    y1: u8,
    /// The word as typed, for the `invalid date format ‘…’` message.
    word: Vec<u8>,
}

/// The grammar of `posix_time_parse` (`lib/posixtm.c:83-161`): 8, 10 or 12 decimal
/// digits, an optional `.ss` of exactly two digits at the end, and each pair inside the
/// bounds that need no calendar (`mktime`'s round-trip at `:180-205` rejects the rest,
/// which is `resolve()`'s job).
///
/// `None` is the reference's one and only message for a bad `-t` word
/// (`touch.c:312-314`), so no `GnuParseError` comes out of this.
pub(crate) fn parse_stamp(b: &[u8]) -> Option<Stamp> {
    let dot = b.iter().position(|c| *c == b'.');
    let digits: &[u8] = match dot {
        Some(p) if b.len() == p + 3 && b[p + 1].is_ascii_digit() && b[p + 2].is_ascii_digit() => {
            &b[..p]
        }
        Some(_) => return None,
        None => b,
    };
    let n = digits.len();
    if !(8..=12).contains(&n) || n % 2 != 0 || !digits.iter().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let pair = |i: usize| -> u8 { (digits[2 * i] - b'0') * 10 + (digits[2 * i + 1] - b'0') };
    let pairs = n / 2;
    let sec: u8 = match dot {
        Some(p) => (b[p + 1] - b'0') * 10 + (b[p + 2] - b'0'),
        None => 0,
    };
    // The leading year comes FIRST, `MMDDhhmm` after it (`lib/posixtm.c:118-127`:
    // `year (tm, p, len - 4)`, then `p += len - 4`).
    let lead = pairs - 4;
    let s = Stamp {
        mon: pair(lead),
        day: pair(lead + 1),
        hour: pair(lead + 2),
        min: pair(lead + 3),
        sec,
        year_pairs: (pairs - 4) as u8,
        y0: if pairs >= 5 { pair(0) } else { 0 },
        y1: if pairs >= 6 { pair(1) } else { 0 },
        word: b.to_vec(),
    };
    // The bounds that need no calendar. A 60th second is kept: `posixtime` allows the
    // leap second as the one after it (`lib/posixtm.c:196-205`).
    if s.mon < 1 || s.mon > 12 || s.day < 1 || s.day > 31 || s.hour > 23 || s.min > 59 || s.sec > 60
    {
        return None;
    }
    Some(s)
}

impl Stamp {
    /// The year GNU reads from the pairs (`year()`, `lib/posixtm.c:48-83`): a two-digit
    /// year 00-68 is 20xx and 69-99 is 19xx (spec card §7, pitfall 2 — for `-t`,
    /// `PDS_PRE_2000` is *not* set, so `:60-66` adds the century instead of refusing),
    /// and no year written at all is the run's current one.
    pub fn resolve_year(&self, now_year: i64) -> i64 {
        match self.year_pairs {
            0 => now_year,
            1 => {
                let yy = i64::from(self.y0);
                if yy <= 68 { 2000 + yy } else { 1900 + yy }
            }
            _ => i64::from(self.y0) * 100 + i64::from(self.y1),
        }
    }

    /// The instant of `year`-`mon`-`day` `hour`:`min`:`sec` in the zone `tz`, or `None`
    /// when the zone has no such local time. This is `posixtime`'s two steps: `mktime`
    /// with `tm_isdst = -1`, and a comparison of the fields that come back with the ones
    /// that went in (`lib/posixtm.c:168-208`); `Tz::local_to_utc` is exactly that pair
    /// (`crates/gvnix-applet-api/src/gnu/tz.rs:330-365`, api-0.92), glibc's search and the
    /// same rejection of a time in a DST gap. A 60th second is read as the 59th and moved
    /// on by one, as `:200-205` does — measured: `-t 202001011200.60` gives 1577880060 in
    /// the reference container and `.61` is `invalid date format`.
    fn resolve_at(&self, year: i64, tz: Tz) -> Option<gnu::Timestamp> {
        let leap60 = self.sec == 60;
        let secs = tz.local_to_utc(
            gnu::CivilTime {
                year,
                month: i64::from(self.mon),
                day: i64::from(self.day),
                hour: i64::from(self.hour),
                minute: i64::from(self.min),
                second: if leap60 { 59 } else { i64::from(self.sec) },
            },
            // `tm_isdst = -1`: the zone decides which side of a change is meant, which is
            // what posixtime passes (`lib/posixtm.c:177`).
            None,
        )?;
        Some(gnu::Timestamp {
            secs: secs + i64::from(leap60),
            nanos: 0,
        })
    }

    /// The instant of the stamp: the year it does not name comes from the stage's clock,
    /// in the run's zone (`lib/posixtm.c:69-78`), and the rest is `resolve_at`. `parse()`
    /// asks this to refuse a bad calendar in the option loop, and `run()` asks it with the
    /// stage's clock to set the times.
    ///
    /// The result is a second-and-nanosecond pair, not nanoseconds: `posixtime` leaves the
    /// value in `time_t` (`lib/posixtm.c:154`) and i64 nanoseconds stop in 2262, which is
    /// not where GNU stops — measured `touch -t 999912312359 f`: exit 0, the file system
    /// clamping it (ext4: 2446-05-10 22:38:55). Reducing through ns made those forms
    /// `invalid date format` here.
    pub fn resolve(&self, now: gnu::Timestamp, tz: Tz) -> Option<gnu::Timestamp> {
        self.resolve_at(self.resolve_year(current_year(now, tz)), tz)
    }

    /// The word as typed, for `invalid date format ‘…’` (`touch.c:312-314`).
    pub fn word(&self) -> Vec<u8> {
        self.word.to_vec()
    }
}

/// The current local year, as `year ()` takes it from `localtime` (`lib/posixtm.c:69-78`).
fn current_year(now: gnu::Timestamp, tz: Tz) -> i64 {
    gnu::format_gnu_time_ts("%Y", now, tz)
        .parse()
        .ok()
        .unwrap_or(1970)
}

// ------------------------------------------------------------------------------------------
// Quoting and the `--time` argument table
// ------------------------------------------------------------------------------------------

/// GNU's `quote (word)`: a word in a message, quoted with `quote` — gnulib's `Locale`
/// quoting style — rather than the file-name style `quoteaf` uses. The bytes are quoted
/// as the run's codeset does (`04` §8, api-0.71), so the result is text by construction.
pub(crate) fn quote_word(b: &[u8]) -> String {
    let cs = gvnix_applet_api::locale::Codeset::current();
    let q = gnu::quotearg(b, gnu::QuotingStyle::Locale, b"", cs);
    // The `Locale` style wraps in U+2018/U+2019 and escapes what the run's codeset does
    // not print, so the bytes it returns are UTF-8 by construction.
    // lint: allow(lossy) quotearg is UTF-8
    String::from_utf8_lossy(&q).into_owned()
}

/// `XARGMATCH ("--time", optarg, time_args, time_masks)` (`touch.c:320-322`): glibc's
/// prefix match over the table (`lib/argmatch.c:83-117`, where two names with the
/// same value are synonyms and not an ambiguity — measured: `--time=a` is
/// `atime`, `--time=atim` is accepted, `--time=mi` is not a prefix of anything,
/// `--time=` matches every entry and is ambiguous). On failure `argmatch_invalid`
/// and `argmatch_valid` print (`lib/argmatch.c:126-160`), then `argmatch_die` exits
/// with status 1 after coreutils' `usage (EXIT_FAILURE)` printed the "Try" line.
fn argmatch_time(value: &[u8]) -> Result<u8, UsageError> {
    let none = TIME_ARGS.len();
    let mut matchind = none;
    let mut ambiguous = false;
    for (i, (name, mask)) in TIME_ARGS.iter().enumerate() {
        if !name.as_bytes().starts_with(value) {
            continue;
        }
        if name.len() == value.len() {
            matchind = i;
            break;
        }
        if matchind == none {
            matchind = i;
        } else if TIME_ARGS[matchind].1 != *mask {
            ambiguous = true;
        }
    }
    if ambiguous {
        return Err(time_error(value, true));
    }
    if matchind == none {
        return Err(time_error(value, false));
    }
    Ok(TIME_ARGS[matchind].1)
}

/// `invalid argument ‘x’ for ‘--time’` or `ambiguous argument ‘…’`, then the valid
/// arguments one line per distinct value with synonyms joined on it (`argmatch_valid`,
/// `lib/argmatch.c:145-160`), and the core's "Try" line (`UsageError.hint`).
fn time_error(value: &[u8], ambiguous: bool) -> UsageError {
    let mut msg = format!(
        "{} argument {} for {}",
        if ambiguous { "ambiguous" } else { "invalid" },
        quote_word(value),
        quote_word(b"--time"),
    );
    msg += "\nValid arguments are:";
    let mut i = 0;
    while i < TIME_ARGS.len() {
        let v = TIME_ARGS[i].1;
        let mut names = vec![quote_word(TIME_ARGS[i].0.as_bytes())];
        let mut j = i + 1;
        while j < TIME_ARGS.len() && TIME_ARGS[j].1 == v {
            names.push(quote_word(TIME_ARGS[j].0.as_bytes()));
            j += 1;
        }
        msg += &format!("\n  - {}", &names.join(", "));
        i = j;
    }
    UsageError::new(msg)
}

/// The `invalid date format ‘…’` refusal for a `-t` word (`touch.c:312-314`): a plain
/// `error (EXIT_FAILURE, …)`, so status 1 and no "Try" line. The same text is an error
/// record in `run()` (a stamp whose calendar round-trip fails is only known there), so
/// the message is built apart from the `UsageError`.
pub(crate) fn invalid_date_msg(v: &[u8]) -> String {
    format!("invalid date format {}", quote_word(v))
}

fn bad_stamp(v: &[u8]) -> UsageError {
    UsageError::fatal(invalid_date_msg(v), 1)
}

// ------------------------------------------------------------------------------------------
// `parse`
// ------------------------------------------------------------------------------------------

pub fn parse(m: &ArgMatches, c: &ParseCtx) -> Result<TouchArgs, UsageError> {
    // The run's clock, read once and carried in `TouchArgs::now` (see there): everything
    // below that asks a question of the current time asks it of this instant, and so does
    // `run()`.
    let now = c.now();
    let mut a = TouchArgs {
        change: 0,
        no_create: false,
        no_deref: false,
        reference: m.get_one::<OsString>(options::REFERENCE).cloned(),
        date: None,
        stamp: None,
        now,
        date_set: false,
        operands: m
            .get_many::<OsString>(options::FILES)
            .map(|v| v.cloned().collect())
            .unwrap_or_default(),
    };

    // --------------------------- the option loop, in glibc's order ---------------------------
    let cmd = command();
    let table = OptTable::new(&cmd);
    for o in scan(&c.args, &table) {
        match o {
            Opt::Access => a.change |= CH_ATIME,
            Opt::Modification => a.change |= CH_MTIME,
            Opt::NoCreate => a.no_create = true,
            Opt::NoDeref => a.no_deref = true,
            Opt::Force => {}
            Opt::Reference => {}
            Opt::Ends => break,
            Opt::Date(v) => a.date = Some(v),
            Opt::Time(v) => {
                // `XARGMATCH`, inside the loop: refused before any later option is read.
                match argmatch_time(&v) {
                    Ok(mask) => a.change |= mask,
                    Err(e) => return Err(e),
                }
            }
            Opt::Timestamp(v) => {
                // `touch.c:309-318`: `posixtime` reads the value inside the loop, and
                // `error (EXIT_FAILURE, …)` stops the program there.
                match parse_stamp(&v) {
                    None => return Err(bad_stamp(&v)),
                    Some(s) => {
                        // `posixtime` does not stop at the grammar: it runs `mktime` and
                        // compares the fields back (`lib/posixtm.c:168-208`), all of it
                        // inside the loop, and a stamp that leaves the year out takes the
                        // current one from `time (NULL)` and `localtime` in that same call
                        // (`lib/posixtm.c:71-79`). So the calendar is asked here too, at the
                        // stage's clock (`ParseCtx::now()`, api-0.95) and in the run's zone
                        // (`ParseCtx::tz()`, api-0.92) — whichever of the three year forms
                        // the word uses. Measured against the reference, and pinned by
                        // goldens `touch-err-stamp-no-operand`,
                        // `touch-err-stamp-before-bad-option`,
                        // `touch-err-stamp-short-no-operand` and
                        // `touch-err-stamp-short-before-bad-option`: a stamp naming a day
                        // the zone does not have is refused before the operand count and
                        // before any later option is read.
                        if s.resolve(now, c.tz()).is_none() {
                            return Err(bad_stamp(&v));
                        }
                        a.stamp = Some(s);
                    }
                }
                a.date_set = true;
            }
        }
    }

    if c.options_cut {
        // 04 §2 (api-0.80): the core's getopt error sits at the argument after these,
        // so only what the loop itself would have reported is returned, and every check
        // GNU makes after its loop (`touch.c:441-524`) is skipped: the conflict, the
        // date form, the operand count.
        return Ok(a);
    }

    // --------------------------- after the loop ---------------------------
    // `touch.c:445-449`: `-t` together with `-r` or `-d` — `error (0, 0, …)` then
    // `usage (EXIT_FAILURE)`: status 1, with the "Try" line (measured).
    if a.date_set && (a.reference.is_some() || a.date.is_some()) {
        return Err(UsageError::new(
            "cannot specify times from more than one source",
        ));
    }

    if let Some(d) = &a.date {
        // Spec card §3: a form the core's gnulib parser reports as `Unsupported` is out of
        // scope, and refused as `UsageError::unsupported`. The verdict comes out of the
        // lexer, before any base, clock or zone is looked at, so it belongs to `parse()`
        // even where the instant does not (with `-r`, below). `parse_gnu_date_zoned`
        // reports `Unsupported` for the same forms the entry points above it do — measured
        // through the core: `Jan 2`, `Thu Jan 01 12:34:00 2015`, `next monday`,
        // `1/2/2026` — and adds only the zone prefix those would not read, so asking the
        // scope here does not widen what `-d` accepts. (Upstream's
        // `test_touch_set_both_date_and_reference` asks for this refusal with a reference
        // present; as in `date`, `applets/date/src/args.rs:766-784`.)
        if let Some(e) = date_scope_error(d, c) {
            return Err(e);
        }
        // An `Invalid` string, on the other hand, is the reference's own
        // `invalid date format` record (`touch.c:112-114`), and the reference reaches it
        // where `date_relative` runs: after the loop but *before* the operand check
        // (`touch.c:469-483`, then `:521-524`), so a date the parser rejects is reported
        // even with no file named — measured: `touch -d bogus` prints
        // `invalid date format ‘bogus’`. With `-r` the reference's stat comes first
        // (`touch.c:445-452`), and `run()` is where the date error belongs there.
        //
        // The verdict is asked at the stage's clock, `ParseCtx::now()` (api-0.95), in the
        // run's zone: the value stored in `TouchArgs::now`, which `run()` uses as the base
        // `date_relative` gets (`run::resolve_times`), so the check here and the store there
        // cannot disagree — not even about `-d now`, which the reference recognises by
        // comparing the result with that same base (`touch.c:364-386`). A relative item's
        // verdict really does depend on the base — `9223372036854775807 seconds` overflows
        // against any 21st-century clock and does not at the epoch — so the clock is the
        // only base that matches the reference, which reports that form as an invalid date
        // even with no operand (NOTES.md, "dates the file system clamps").
        if a.reference.is_none()
            && let Some(e) = date_value_error(d, c, now)
        {
            return Err(e);
        }
    }

    // `touch.c:521-524`: `error (0, 0, "missing file operand")` then
    // `usage (EXIT_FAILURE)` — status 1 with the "Try" line (measured).
    if a.operands.is_empty() {
        return Err(UsageError::new("missing file operand"));
    }
    Ok(a)
}

/// A `-d` form outside the pilot subset: `UsageError::unsupported`, as docs/04's
/// `parse_gnu_date` row and spec card §3 require. This is the part of the verdict the
/// core's lexer gives before it looks at a base, a clock or a zone, so it can be asked
/// here even where the instant cannot (`-r`), and no later stage can disagree with it.
/// The zoned entry point is asked because it is the one `run()` uses: the entry points
/// above it refuse a `TZ="…"` prefix as `Unsupported`, which would make an in-scope date
/// look out of scope.
fn date_scope_error(b: &[u8], p: &ParseCtx) -> Option<UsageError> {
    let text = std::str::from_utf8(b).ok()?;
    match gnu::parse_gnu_date_zoned(text, gnu::Timestamp::from_nanos(0), p.tz()) {
        Err(GnuParseError::Unsupported) => Some(UsageError::unsupported(&format!("-d {text}"))),
        _ => None,
    }
}

/// A `-d` string the core's parser refuses, in the shape the core refuses it: an invalid
/// one is the reference's single message (`touch.c:112-114` →
/// `invalid date format`, status 1, no "Try" line).
///
/// Asked at the stage's clock (`now`, from `ParseCtx::now()`, api-0.95 — the instant
/// `RunCtx::now()` reports) because `date_relative` asks at the current time
/// (`touch.c:366-367`), and a relative item's verdict depends on that base. `run()` asks
/// at the same instant, carried in `TouchArgs::now` (`run::resolve_times`), so the two
/// cannot disagree.
///
/// The zoned entry point is asked, the instant-shaped one `run()` uses. The ns-shaped
/// `parse_gnu_date` adds a ceiling of its own at i64 nanoseconds — years outside about
/// 1677–2262 come back `Overflow` — and the reference has no such ceiling: measured in
/// the pinned container on ext4, `-d 3000-01-01`, `-d 0001-01-01`,
/// `-d @999999999999999999` and `-d '@9223372036854775807'` all exit 0 with the file
/// system clamping them to 1901-12-13 20:45:52 or 2446-05-10 22:38:55, while
/// `-d @99999999999999999999` and `-d '99999999999999999999999 days'` are
/// `invalid date format`. The zoned parser answers every one of those as GNU does, `@` of
/// exactly `i64::MIN` included (api-0.94: its lexer accumulates a signed number towards
/// its own sign, as GNU's does). An
/// arithmetic overflow in it is the same refusal, since the reference's parser fails the
/// same way (`99999999999999999999999 days`).
fn date_value_error(b: &[u8], p: &ParseCtx, now: gnu::Timestamp) -> Option<UsageError> {
    let text = std::str::from_utf8(b).ok()?;
    match gnu::parse_gnu_date_zoned(text, now, p.tz()) {
        Ok(_) => None,
        // Out of scope is `date_scope_error`'s answer, and it was asked first.
        Err(GnuParseError::Unsupported) => None,
        // `Invalid`, and an arithmetic `Overflow` too: the reference's parser fails on
        // those the same way it fails on any other invalid date.
        Err(_) => Some(bad_stamp(b)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A rejected value is either `UsageError.fatal` (GNU's `error (EXIT_FAILURE, 0, …)`
    // inside the loop: `code = Some(1)`, no "Try" line — `touch.c:312-314`) or
    // `UsageError.new` (glibc's `argparse`/`usage (EXIT_FAILURE)`: the Try line, the
    // applet's `USAGE_EXIT` — `touch.c:320-322`, `:522`). Both shapes are checked here,
    // and every expected string is the reference's own (`cargo xtask gnu-run touch -- …`,
    // the same bytes as the goldens in tests/golden/errors.yaml).

    /// What the core does with these arguments (04 §2): the getopt model first. When it
    /// fails at argument *k*, `touch` opts into `OPTIONS_IN_ORDER` (`lib.rs`), so `parse`
    /// runs again on the arguments before *k* with `options_cut` set, and its error, if it
    /// has one, is what the user sees instead of getopt's.
    fn core_parse(argv: &[&str]) -> Result<TouchArgs, UsageError> {
        core_parse_env(argv, &[])
    }

    /// The clock a test's `ParseCtx` reports (api-0.95): outside a dispatcher run,
    /// `ParseCtx::now()` reads `GVNIX_TEST_NOW` from that context's own env. It is the
    /// instant the golden harness pins for both sides (`xtask/src/exec.rs:13`, and the
    /// container's `FAKETIME`) and `run::tests::NOW_NS` — 2026-01-01 T00:00:00 UTC — so a
    /// test that asks anything of a relative date gets the reference's answer rather than
    /// one that follows the host's clock.
    const TEST_NOW: &str = "2026-01-01T00:00:00Z";

    /// The same with a stage environment: `parse()` reaches the run's zone through
    /// `ParseCtx::tz()` (api-0.92), which is `TZ` and `TZDIR` in it, and its clock through
    /// `ParseCtx::now()` (api-0.95), which is `GVNIX_TEST_NOW` in it.
    fn core_parse_env(argv: &[&str], env: &[(&str, &str)]) -> Result<TouchArgs, UsageError> {
        let mut full: Vec<(&str, &str)> = vec![("GVNIX_TEST_NOW", TEST_NOW)];
        full.extend(env.iter().cloned());
        let cmd = command();
        let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
        let (args, cut): (Vec<OsString>, bool) = match OptTable::new(&cmd).check_at(&raw) {
            Ok(_) => (raw, false),
            Err((at, _)) => (raw[..at].to_vec(), true),
        };
        let m = cmd
            .try_get_matches_from(
                std::iter::once(OsString::from("touch")).chain(args.iter().cloned()),
            )
            .expect("clap takes the arguments before the option getopt failed on");
        parse(
            &m,
            &ParseCtx {
                prog: "touch".into(),
                args,
                options_cut: cut,
                env: full
                    .iter()
                    .map(|(k, v)| (OsString::from(k), OsString::from(v)))
                    .collect(),
                ..Default::default()
            },
        )
    }

    fn parsed(argv: &[&str]) -> TouchArgs {
        core_parse(argv).expect("parse")
    }

    /// The message the core itself would print for a getopt error: `parse()` must not
    /// answer for any of these (they are checked against `touch.c:277`'s optstring).
    fn getopt_error(argv: &[&str]) -> Option<String> {
        let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
        match OptTable::new(&command()).check_at(&raw) {
            Ok(_) => None,
            Err((_, m)) => Some(m),
        }
    }

    /// `argmatch_valid`'s list (`lib/argmatch.c:145-160`): one line per distinct value,
    /// the synonyms of that value joined on it, in `time_args` order (`touch.c:95-104`).
    const TIME_LIST: &str =
        "\nValid arguments are:\n  - ‘atime’, ‘access’, ‘use’\n  - ‘mtime’, ‘modify’";

    /// `argmatch_invalid`/`argmatch_ambiguous` plus that list (`lib/argmatch.c:126-160`).
    fn time_refusal(kind: &str, word: &str) -> String {
        let quoted = if word.is_empty() {
            "‘’".to_string()
        } else {
            format!("‘{word}’", word = word)
        };
        format!(
            "{kind} argument {quoted} for ‘--time’{list}",
            kind = kind,
            list = TIME_LIST
        )
    }

    /// The flag set of spec card §2, one flag at a time.
    #[test]
    fn every_in_scope_flag_is_read() {
        assert_eq!(parsed(&["-a", "f"]).change, CH_ATIME);
        assert_eq!(parsed(&["-m", "f"]).change, CH_MTIME);
        assert!(parsed(&["-c", "f"]).no_create);
        assert!(parsed(&["--no-create", "f"]).no_create);
        assert!(parsed(&["-h", "f"]).no_deref);
        assert!(parsed(&["--no-dereference", "f"]).no_deref);
        assert_eq!(
            parsed(&["-r", "ref", "f"]).reference,
            Some(OsString::from("ref"))
        );
        assert_eq!(parsed(&["-d", "@0", "f"]).date, Some(b"@0".to_vec()));
        assert!(
            parsed(&["-t", "202001011200", "f"]).date_set,
            "GNU's `date_set` (`touch.c:316`)"
        );
        assert_eq!(parsed(&["--time=atime", "f"]).change, CH_ATIME);
        assert_eq!(parsed(&["--time=mtime", "f"]).change, CH_MTIME);
        // `-f` is accepted and ignored (`touch.c:296`, `FORCE_IGNORED`): nothing changes.
        let one = parsed(&["-f", "f"]);
        assert_eq!(one.change, 0);
        assert!(!one.no_create);
        assert!(!one.no_deref);
        assert_eq!(one.operands, vec![OsString::from("f")]);
    }

    /// A flag given twice is one flag, and the last value wins (`args_override_self`,
    /// as glibc's single variable is: measured `touch -c -c f`, `touch -t 8 -t 12 f`).
    #[test]
    fn a_repeated_flag_or_value_is_one_value() {
        assert_eq!(
            parsed(&["-c", "-c", "f"]).operands,
            vec![OsString::from("f")]
        );
        let t = parsed(&["-t", "01010101", "-t", "202001021530", "f"])
            .stamp
            .unwrap();
        assert_eq!(t.word, b"202001021530".to_vec());
        assert_eq!(
            (t.year_pairs, t.mon, t.day, t.hour, t.min),
            (2u8, 1u8, 2u8, 15u8, 30u8),
            "the second -t is the stamp"
        );
        assert_eq!(
            parsed(&["-d", "now", "-d", "@0", "f"]).date,
            Some(b"@0".to_vec())
        );
        assert_eq!(
            parsed(&["-r", "a", "-r", "b", "f"]).reference,
            Some(OsString::from("b"))
        );
        // `-am` is one cluster: both bits, as `touch.c:280` and `:300` set them in one pass.
        assert_eq!(parsed(&["-am", "f"]).change, CH_ATIME | CH_MTIME);
        // A value attached to the cluster is the rest of the cluster (glibc, `touch.c:309`).
        assert_eq!(
            parsed(&["-t202001011200", "f"]).stamp.unwrap().word,
            b"202001011200".to_vec()
        );
        assert_eq!(parsed(&["-d@0", "f"]).date, Some(b"@0".to_vec()));
        // `-a -a` is the flag once: an ORed bit stays one bit.
        assert_eq!(parsed(&["-a", "-a", "f"]).change, CH_ATIME);
    }

    /// `--time=WORD` is GNU's `argmatch` (`touch.c:320-322`, `lib/argmatch.c:83-160`): an
    /// exact name, an unambiguous prefix, and the two refusals.
    #[test]
    fn the_time_word_is_argmatched() {
        for (flag, mask) in [
            ("--time=atime", CH_ATIME),
            ("--time=access", CH_ATIME),
            ("--time=use", CH_ATIME),
            ("--time=mtime", CH_MTIME),
            ("--time=modify", CH_MTIME),
        ] {
            assert_eq!(parsed(&[flag, "f"]).change, mask, "{flag}");
        }
        // glibc treats names carrying the same value as synonyms, not as an ambiguity
        // (`lib/argmatch.c:138-147` compares `arg_values`): measured, `touch --time=m f`,
        // `--time=mo f` and `--time=at f` all exit 0 — no prefix of these five names
        // reaches two different values.
        assert_eq!(parsed(&["--time=a", "f"]).change, CH_ATIME);
        assert_eq!(parsed(&["--time=atim", "f"]).change, CH_ATIME);
        assert_eq!(parsed(&["--time=at", "f"]).change, CH_ATIME);
        assert_eq!(parsed(&["--time=u", "f"]).change, CH_ATIME);
        assert_eq!(parsed(&["--time=m", "f"]).change, CH_MTIME);
        assert_eq!(parsed(&["--time=mo", "f"]).change, CH_MTIME);
        // A word that matches nothing: `argmatch_invalid` (`lib/argmatch.c:126-131`).
        let e = core_parse(&["--time=mi", "f"]).expect_err("mi matches no name");
        assert_eq!(e.message, time_refusal("invalid", "mi"));
        assert!(
            e.hint,
            "`argmatch_die` ends with usage (EXIT_FAILURE) (touch.c:320-322)"
        );
        assert_eq!(
            e.code, None,
            "the status is the applet's USAGE_EXIT: 1 (measured)"
        );
        // The empty word matches every name, so it is *ambiguous*, not invalid (measured:
        // `touch --time= f` → `ambiguous argument ‘’ for ‘--time’`; golden
        // `touch-err-time-empty`).
        let e = core_parse(&["--time=", "f"]).expect_err("empty word is ambiguous");
        assert_eq!(e.message, time_refusal("ambiguous", ""));
        assert_eq!(e.code, None);
        // glibc takes the next word for a `required_argument` option, so `--time f`
        // reads the word `f` and `argmatch` refuses it (measured:
        // `cargo xtask gnu-run touch -- --time f`). Only `--time` with no word after it
        // is getopt's own line, which `parse` must not answer for.
        assert_eq!(
            core_parse(&["--time", "f"])
                .expect_err("f is the value")
                .message,
            time_refusal("invalid", "f")
        );
        assert_eq!(
            getopt_error(&["--time"]),
            Some("option '--time' requires an argument".to_string())
        );
    }

    /// Spec card §7 pitfall 1: `-a` and `--time=mtime` together change both times
    /// (`change_times` is ORed; zero means "both", `touch.c:455-458`).
    #[test]
    fn the_time_selection_ors_as_change_times_does() {
        assert_eq!(
            parsed(&["-a", "--time=modify", "f"]).change,
            CH_ATIME | CH_MTIME
        );
        assert_eq!(
            parsed(&["--time=atime", "-m", "f"]).change,
            CH_ATIME | CH_MTIME
        );
        assert_eq!(
            parsed(&["-a", "--time=mtime", "f"]).change,
            CH_ATIME | CH_MTIME
        );
        // With neither flag the mask stays 0, which `run()` turns into "both".
        assert_eq!(parsed(&["f"]).change, 0);
    }

    /// `-t` together with `-r` or `-d` is "two sources of time"; the check is *after* the
    /// option loop (`touch.c:445-449`), so an invalid `-t` value is what the user hears
    /// first. Both messages are goldens: `touch-err-two-sources`,
    /// `touch-err-two-sources-date`, `touch-err-stamp-then-*`.
    #[test]
    fn the_two_time_sources_conflict() {
        for argv in [
            vec!["-t", "202001011200", "-r", "ref", "f"],
            vec!["-t", "202001011200", "-d", "@0", "f"],
            vec!["-d", "@0", "-t", "202001011200", "f"],
        ] {
            let e = core_parse(&argv).expect_err("two sources");
            assert_eq!(
                e.message, "cannot specify times from more than one source",
                "{argv:?}"
            );
            assert!(e.hint, "`usage (EXIT_FAILURE)` follows (touch.c:445-449)");
            assert_eq!(e.code, None, "status 1 = USAGE_EXIT (measured)");
        }
        // The order: the loop's `invalid date format` first, and no "Try" line in it.
        let e = core_parse(&["-t", "bad", "-r", "ref", "f"])
            .expect_err("the value is refused in the loop");
        assert_eq!(e.message, "invalid date format ‘bad’");
        assert!(!e.hint, "error (EXIT_FAILURE, 0, …) (touch.c:312-314)");
        assert_eq!(e.code, Some(1));
        // `-r` with `-d` is not a conflict: `-d` is read against the reference's times
        // (`touch.c:455-463`), which is `run()`'s.
        assert!(core_parse(&["-r", "ref", "-d", "+5 days", "f"]).is_ok());
    }

    /// `OPTIONS_IN_ORDER` (api-0.80, 04 §2 "Value errors before a later getopt error"): a
    /// `-t` value or a `--time` word is checked where glibc's loop reaches it, before any
    /// later option, and `ctx.options_cut` marks the point where the loop stopped.
    #[test]
    fn a_value_refusal_stops_the_option_loop() {
        // The cut is at `-Q`: `parse` sees `-t bad`, refuses it, and the core's
        // `invalid option -- 'Q'` is never printed (golden `touch-err-stamp-unknown`).
        let e = core_parse(&["-t", "bad", "-Q"]).expect_err("the cut parse refuses the value");
        assert_eq!(e.message, "invalid date format ‘bad’");
        assert_eq!(e.code, Some(1));
        assert!(!e.hint);
        // A name after the failing option is not looked at either: the reference never
        // reaches its operands, so a missing file is not what is reported.
        let e = core_parse(&["-t", "bad", "does-not-exist"]).expect_err("the value comes first");
        assert_eq!(e.message, "invalid date format ‘bad’");
        // Both values bad: the one the loop reaches first wins, in either order
        // (goldens `touch-err-time-then-stamp`, `touch-err-stamp-then-time`).
        assert_eq!(
            core_parse(&["--time=x", "-t", "bad", "f"])
                .expect_err("time first")
                .message,
            time_refusal("invalid", "x")
        );
        assert_eq!(
            core_parse(&["-t", "bad", "--time=x", "f"])
                .expect_err("stamp first")
                .message,
            "invalid date format ‘bad’"
        );
        // The other order: getopt fails before the value, so what `parse` is given is
        // nothing, and it must answer `Ok` — the core prints its own error (golden
        // `touch-err-unknown-then-stamp`: `invalid option -- 'Q'` and the Try line only).
        let a = core_parse(&["-Q", "-t", "bad"]).expect("Ok: the core answers for -Q");
        assert!(a.stamp.is_none());
        // What GNU checks after its loop is skipped at a cut: no operand count check
        // (`touch.c:521-524`), no conflict (`:445-449`), no `-d` form (`:465-483`).
        assert!(core_parse(&["-t", "202001011200", "-r", "ref", "-Q"]).is_ok());
        assert!(core_parse(&["-d", "Jan 2", "-Q"]).is_ok());
        // The cut point is glibc's: `--` ends the options, so what follows is a name
        // (measured: `touch -- -t f` creates the two files `-t` and `f`).
        let a = parsed(&["--", "-t", "--time=atime"]);
        assert_eq!(
            a.operands,
            vec![OsString::from("-t"), OsString::from("--time=atime")],
            "after `--` nothing is an option"
        );
        assert!(a.stamp.is_none());
        assert_eq!(a.change, 0);
    }

    /// The usage errors: no operand, and a flag that does not exist (`touch.c:277`).
    #[test]
    fn the_usage_errors_are_the_references() {
        // `touch.c:521-524`: `error (0, 0, "missing file operand")` then `usage
        // (EXIT_FAILURE)` — the Try line, status 1 (measured; golden `touch-err-no-operand`).
        let e = core_parse(&[]).expect_err("no operand");
        assert_eq!(e.message, "missing file operand");
        assert!(e.hint);
        assert_eq!(e.code, None);
        // A letter or name that is not in GNU's optstring is the core's message, so
        // `parse()` must stay silent about it (04 §2). Goldens `touch-err-usage`,
        // `touch-err-unknown-then-stamp`, and rows of tests/gnu-diff.yaml.
        for (argv, want) in [
            (vec!["-v", "f"], "invalid option -- 'v'"),
            (vec!["-Q", "f"], "invalid option -- 'Q'"),
            (vec!["--bogus", "f"], "unrecognized option '--bogus'"),
            (vec!["-n", "f"], "invalid option -- 'n'"),
        ] {
            assert_eq!(getopt_error(&argv), Some(want.to_string()), "{argv:?}");
            assert!(
                core_parse(&argv).is_ok(),
                "{argv:?}: the core reports this, not parse"
            );
        }
        // A long name that is a prefix of two of touch's options is glibc's ambiguity
        // list, in `longopts` declaration order (`touch.c:82-92`): measured
        // `option '--n' is ambiguous; possibilities: '--no-create' '--no-dereference'`.
        assert_eq!(
            getopt_error(&["--n", "f"]),
            Some(
                "option '--n' is ambiguous; possibilities: '--no-create' '--no-dereference'"
                    .to_string()
            )
        );
    }

    /// Spec card §7 pitfall 2 and `lib/posixtm.c:83-161`: the leading digit pairs are
    /// the year, and `MMDDhhmm` comes after them (`:118-127` `year (tm, p, len - 4)`),
    /// never before.
    #[test]
    fn a_stamp_is_read_by_posixtm() {
        // 12 digits `CCYYMMDDhhmm`.
        let t = parsed(&["-t", "202001021530", "f"]).stamp.unwrap();
        assert_eq!(
            (t.year_pairs, t.y0, t.y1, t.mon, t.day, t.hour, t.min, t.sec),
            (2u8, 20u8, 20u8, 1u8, 2u8, 15u8, 30u8, 0u8)
        );
        assert_eq!(
            t.resolve_year(2026),
            2020,
            "the year as written, not from the clock"
        );
        // 8 digits `MMDDhhmm`: the year is the run's current one (`lib/posixtm.c:69-78`).
        let t = parsed(&["-t", "01021530", "f"]).stamp.unwrap();
        assert_eq!(
            (t.year_pairs, t.mon, t.day, t.hour, t.min),
            (0u8, 1u8, 2u8, 15u8, 30u8)
        );
        assert_eq!(t.resolve_year(2026), 2026);
        // 10 digits `YYMMDDhhmm`: the first pair is the year.
        let t = parsed(&["-t", "2001021530", "f"]).stamp.unwrap();
        assert_eq!(
            (t.year_pairs, t.y0, t.mon, t.day, t.hour, t.min),
            (1u8, 20u8, 1u8, 2u8, 15u8, 30u8)
        );
        assert_eq!(t.resolve_year(2026), 2020);
        // `[.ss]` (`lib/posixtm.c:153-161`), including the 60th second `posixtime` allows.
        assert_eq!(
            parsed(&["-t", "202001021530.45", "f"]).stamp.unwrap().sec,
            45u8
        );
        assert_eq!(
            parsed(&["-t", "202001021530.60", "f"]).stamp.unwrap().sec,
            60u8
        );
        // The two-digit year rule (card §7 pitfall 2): 69-99 is 19xx, 00-68 is 20xx.
        // `lib/posixtm.c:60-66` refuses anything below 69 only when `PDS_PRE_2000` is
        // set, which the `-t` call (`touch.c:310`) does not set.
        assert_eq!(
            parsed(&["-t", "6901010000", "f"])
                .stamp
                .unwrap()
                .resolve_year(2026),
            1969
        );
        assert_eq!(
            parsed(&["-t", "6801010000", "f"])
                .stamp
                .unwrap()
                .resolve_year(2026),
            2068
        );
        assert_eq!(
            parsed(&["-t", "9901010000", "f"])
                .stamp
                .unwrap()
                .resolve_year(2026),
            1999
        );
        assert_eq!(
            parsed(&["-t", "0001010000", "f"])
                .stamp
                .unwrap()
                .resolve_year(2026),
            2000
        );
    }

    /// Which bad `-t` words the grammar refuses, where the reference does: inside the
    /// loop (`touch.c:309-318`). Quoting is `quote (word)`, gnulib's Locale style.
    #[test]
    fn a_bad_stamp_is_the_references_line() {
        for (bad, quoted) in [
            ("", "‘’"),
            ("bad", "‘bad’"),
            ("202001021530.61", "‘202001021530.61’"),
            ("13010100", "‘13010100’"),
            ("202001021530x", "‘202001021530x’"),
            ("12345", "‘12345’"),
            ("2020010215304", "‘2020010215304’"),
            ("2013010100", "‘2013010100’"),
        ] {
            let e = core_parse(&["-t", bad, "f"]).expect_err("{bad} must be refused");
            assert_eq!(e.message, format!("invalid date format {quoted}"), "{bad}");
            assert_eq!(e.code, Some(1), "{bad}");
            assert!(
                !e.hint,
                "{bad}: a value refusal in the loop prints no Try line"
            );
        }
    }

    /// A stamp the calendar refuses is refused where the reference refuses it. `posixtime`
    /// runs `mktime` and compares the fields back *inside* the option loop
    /// (`lib/posixtm.c:168-208`), so `parse()` answers it for every year form: measured
    /// `touch -t 202602301200` (no operand) says `invalid date format`, not
    /// `missing file operand`, and `touch -t 202602301200 --bogus f` says it rather than
    /// the option's refusal — and the same two with the year left out, whose year
    /// `posixtime` takes from the clock (`lib/posixtm.c:71-79`), which is
    /// `ParseCtx::now()` here (api-0.95). Goldens `touch-err-stamp-no-operand`,
    /// `touch-err-stamp-before-bad-option`, `touch-err-stamp-short-no-operand` and
    /// `touch-err-stamp-short-before-bad-option` are the reference's answers to those four.
    #[test]
    fn a_stamp_the_calendar_refuses_is_refused_in_the_loop() {
        for word in ["202602300000", "202009310000", "201902290000"] {
            let e = core_parse(&["-t", word, "f"]).expect_err("{word}: no such day");
            assert_eq!(e.message, format!("invalid date format ‘{word}’"), "{word}");
            assert_eq!(e.code, Some(1), "{word}: `error (EXIT_FAILURE, …)`");
            assert!(
                !e.hint,
                "{word}: a value refusal in the loop prints no Try line"
            );
        }
        // A local time the run's zone does not exist in: the hour New York jumps over on
        // 2026-03-08. The zone comes from the stage environment, the same one `run()`
        // reads (`ParseCtx::tz()` = `RunCtx::tz()`, api-0.92).
        let zones = concat!(env!("CARGO_MANIFEST_DIR"), "/../../vendor/tzdata/2026f");
        let e = core_parse_env(
            &["-t", "202603080230", "f"],
            &[("TZ", "America/New_York"), ("TZDIR", zones)],
        )
        .expect_err("02:30 does not occur in New York on 2026-03-08");
        assert_eq!(e.message, "invalid date format ‘202603080230’");
        assert_eq!(e.code, Some(1));
        // The same for a word that leaves the year out: `posixtime` takes it from
        // `time (NULL)` (`lib/posixtm.c:71-79`) in the same call, so the loop answers with
        // it too. 2026 — the clock these tests pin, `TEST_NOW` — is not a leap year, so
        // February 29th is refused. (Measured against the reference with the same pinned
        // clock: goldens `touch-err-stamp-short-no-operand`,
        // `touch-err-stamp-short-before-bad-option`.)
        let e = core_parse(&["-t", "02291200", "f"]).expect_err("2026-02-29: no such day");
        assert_eq!(e.message, "invalid date format ‘02291200’");
        assert_eq!(e.code, Some(1));
        assert!(!e.hint, "a value refusal in the loop prints no Try line");
        // A year-less stamp in a zone that has no such local time is refused the same way.
        // The year is taken as `localtime (&now)` does (`lib/posixtm.c:71-79`), so it is the
        // year *in the run's zone*: the clock these tests pin, 2026-01-01 T00:00 UTC, is
        // 2025-12-31 19:00 in New York, so the year is 2025 and that year's spring-forward
        // hour is 2025-03-09 02:30. (`-t 03080230` in the same zone is an ordinary half
        // hour: golden `touch-t-short-year-from-zone` records the reference accepting it,
        // which is what says the year came from the zone and not from UTC.)
        let e = core_parse_env(
            &["-t", "03090230", "f"],
            &[("TZ", "America/New_York"), ("TZDIR", zones)],
        )
        .expect_err("2025-03-09 02:30 does not occur in New York");
        assert_eq!(e.message, "invalid date format ‘03090230’");
        // 2020 is a leap year, and a 60th second becomes the second after the 59th.
        let now = gnu::Timestamp::from_nanos(1_767_225_600_000_000_000);
        let t = parsed(&["-t", "202002291200.60", "f"]).stamp.unwrap();
        assert_eq!(
            t.resolve(now, Tz::utc()),
            Some(gnu::Timestamp::from_nanos(1_582_977_660_000_000_000)),
            "2020-02-29 12:00:60 UTC (measured in the container)"
        );
        let t = parsed(&["-t", "202001010000.00", "f"]).stamp.unwrap();
        assert_eq!(
            t.resolve(now, Tz::utc()),
            Some(gnu::Timestamp::from_nanos(1_577_836_800_000_000_000)),
            "2020-01-01 00:00:00 UTC"
        );
        // And a year-less stamp resolves with the year of that same clock: `-t 01021530`
        // is 2026-01-02 15:30 UTC, the instant the reference stores for it with this clock
        // (`run::tests::FROM_CLOCK_NS`).
        let t = parsed(&["-t", "01021530", "f"]).stamp.unwrap();
        assert_eq!(
            t.resolve(now, Tz::utc()),
            Some(gnu::Timestamp::from_nanos(1_767_367_800_000_000_000)),
            "the year of the stage's clock, in the run's zone (lib/posixtm.c:69-78)"
        );
    }

    /// The `-d` refusals: a form outside the pilot subset is the core's
    /// `UsageError::unsupported` message (04 §Helpers, `GnuParseError::Unsupported`, card
    /// §3), an invalid one is the reference's (`touch.c:112-114`). A date whose instant
    /// only the *file system* refuses is not a refusal here: the reference takes any year
    /// `time_t` holds and lets the file system clamp it, measured in the pinned container
    /// on ext4 — `-d 0000-01-01` and `-d 3000-01-01` exit 0 (1901-12-13 20:45:52 and
    /// 2446-05-10 22:38:55, the ext4 limits). Only the parser's own arithmetic overflow is
    /// the reference's message, and it is the same one as any other invalid date
    /// (measured: `-d '99999999999999999999999 days'` and `-d @99999999999999999999`).
    #[test]
    fn a_date_value_is_rejected_the_way_the_core_says_it() {
        for text in ["Jan 2", "jan 2 2026", "next monday", "1/2/2026"] {
            let e = core_parse(&["-d", text, "f"]).expect_err("{text} is out of scope");
            assert_eq!(
                e.message,
                format!(
                    "option '-d {text}' is not supported by gvnix yet",
                    text = text
                ),
                "{text}"
            );
            assert!(
                e.hint,
                "`UsageError.unsupported` keeps the Try line (golden touch-err-date-unsupported)"
            );
        }
        // The scope refusal does not wait for a base: it is asked even with `-r`, where
        // the *instant* is left to `run()` because the reference's stat comes first there
        // (`touch.c:445-452`). A form is out of the pilot subset whatever the base, and no
        // later stage can answer it differently (the port of upstream's
        // `test_touch_set_both_date_and_reference` asks for this with a reference present).
        let e = core_parse(&["-d", "Jan 2", "-r", "ref", "f"])
            .expect_err("out of scope, with a reference asked too");
        assert_eq!(e.message, "option '-d Jan 2' is not supported by gvnix yet");
        assert!(e.hint, "`UsageError.unsupported` keeps the Try line");
        // An *invalid* date is not refused here when a reference is asked: the reference
        // comes first, so that refusal is `run()`'s
        // (`run::tests::a_date_is_read_against_the_reference`).
        assert!(core_parse(&["-d", "2005-43-21", "-r", "ref", "f"]).is_ok());
        // A date the parser rejects is the reference's message, status 1, no Try line
        // (golden `touch-bad-date`).
        let e = core_parse(&["-d", "2005-43-21", "f"]).expect_err("invalid date");
        assert_eq!(e.message, "invalid date format ‘2005-43-21’");
        assert_eq!(e.code, Some(1));
        assert!(!e.hint);
        // A relative item whose arithmetic overflows: the reference refuses it the same
        // way (measured, exit 1); the core reports `Overflow`, and both give this. The
        // third is relative, so its verdict belongs to the base — against the stage's clock
        // it overflows here exactly as `run()` finds it overflowing there.
        for bad in [
            "99999999999999999999999 days",
            "@99999999999999999999",
            "9223372036854775807 seconds",
        ] {
            let e = core_parse(&["-d", bad, "f"]).expect_err("{bad} overflows");
            assert_eq!(e.message, format!("invalid date format ‘{bad}’"), "{bad}");
            assert_eq!(e.code, Some(1));
            assert!(!e.hint, "an error record, not a usage error");
        }
        // The pilot forms the core's parser accepts parse here; the instant is `run()`'s.
        // The far ones are in this list because the reference accepts them too — see its
        // measured exit statuses in NOTES.md and the golden cases.
        for good in [
            "now",
            "yesterday",
            "+5 minutes",
            "1 day ago",
            "2020-01-01T12:00:00",
            "@0",
            "@-1",
            "2020-01-01 12:00 +0000",
            "0000-01-01",
            "0001-01-01",
            "9999-01-01",
            "3000-01-01",
            "275760-09-13",
            "@999999999999999999",
            "@9223372036854775807",
            "@-9223372036854775808",
        ] {
            assert!(core_parse(&["-d", good, "f"]).is_ok(), "{good} must parse");
        }
    }

    /// `-d` is refused *after* the loop but *before* the operand count check
    /// (`touch.c:465-483`, then `:521-524`): measured, `touch -d bogus` names no file and
    /// still says `invalid date format ‘bogus’`.
    #[test]
    fn a_date_refusal_comes_before_the_operand_check() {
        let e = core_parse(&["-d", "2005-43-21"]).expect_err("no operand either");
        assert_eq!(e.message, "invalid date format ‘2005-43-21’");
        // A *relative* date is asked at the stage's clock, the base `date_relative` uses
        // (`touch.c:366-367`), so the one that only overflows against a 21st-century clock
        // is refused here too — before the operand count, which is the reference's order
        // (measured: golden `touch-err-date-relative-no-operand`).
        let e = core_parse(&["-d", "9223372036854775807 seconds"]).expect_err("no operand");
        assert_eq!(
            e.message,
            "invalid date format ‘9223372036854775807 seconds’"
        );
        assert_eq!(e.code, Some(1));
        assert!(!e.hint);
        // Out of scope is not the same thing as invalid: the pilot refusal is the core's
        // wording even with no operand.
        assert_eq!(
            core_parse(&["-d", "Jan 2"])
                .expect_err("out of scope")
                .message,
            "option '-d Jan 2' is not supported by gvnix yet"
        );
        // With `-r` the reference's stat comes first (`touch.c:445-452`): `parse` carries
        // no date error for it, `run()` reports it there.
        assert!(core_parse(&["-r", "ref", "-d", "2005-43-21", "f"]).is_ok());
    }

    /// No `+` in the optstring (`touch.c:277`): options and operands permute, and
    /// `--` ends the options.
    #[test]
    fn operand_order_is_glibc_permutation() {
        let a = parsed(&["f", "-c", "g"]);
        assert!(a.no_create);
        assert_eq!(a.operands, vec![OsString::from("f"), OsString::from("g")]);
        // `-` is an operand named `-`, which `run()` treats as standard output
        // (`touch.c:127`).
        assert_eq!(parsed(&["-"]).operands, vec![OsString::from("-")]);
        // A value that looks like an option is still a value (glibc takes the next word
        // for a `required_argument` option): measured, `touch -t -5 f` reads `-5` and
        // refuses it as a date, which is what `-- -5` (a file named `-5`) is not.
        let e = core_parse(&["-t", "-5", "f"]).expect_err("the value is read, then refused");
        assert_eq!(e.message, "invalid date format ‘-5’");
        assert_eq!(e.code, Some(1));
        assert_eq!(
            parsed(&["--", "-5", "f"]).operands,
            vec![OsString::from("-5"), OsString::from("f")]
        );
    }
}
