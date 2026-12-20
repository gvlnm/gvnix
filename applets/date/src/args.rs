use gvnix_applet_api::gnu::{self, GnuParseError, Tz, parse_gnu_date_zoned};
use gvnix_applet_api::prelude::*;

use crate::upstream::{
    DEFAULT_FORMAT, Iso8601Format, RFC_EMAIL_FORMAT, Rfc3339Format, iso_8601_format,
    rfc_3339_format,
};

// In-scope flags (spec card §2), all of them:
//
//   +FORMAT                      the output format, through `gnu::format_gnu_time`
//   -d, --date=STRING           the instant to print, through `gnu::parse_gnu_date_zoned`
//   -f, --file=DATEFILE         one date per line of DATEFILE
//   -I[FMT], --iso-8601[=FMT]   date/hours/minutes/seconds/ns
//   -R, --rfc-email             RFC 5322 (`--rfc-822`, `--rfc-2822` are the same option)
//   --rfc-3339=FMT              date/seconds/ns
//   -r, --reference=FILE        FILE's mtime
//   -s, --set=STRING            set the clock (Admin) — refused: the core has no clock
//                               API, see CONTRACT_REQUEST.md
//   -u, --utc, --universal      UTC
//
// Refused, listed in `--help` so that GNU's option table is complete:
//
//   --debug                     spec card §3 (out of scope)
//   --resolution                GNU 9.4 has it; the card lists it in neither §2 nor §3,
//                               and the core has no `clock_getres` (CONTRACT_REQUEST.md §2)
//
// upstream: src/uu/date/src/date.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uu_app`),
// adapted (08 §1.1 approach 3): GNU's help strings instead of `uucore::translate!`; the long
// options declared in GNU's `long_options` order (date.c:87-101) so the core's ambiguity
// wording follows glibc's; `--resolution` and `--debug` declared even though they are
// refused, because `--help` must list them; upstream's `ShortcutValueParser` on the two FMT
// options replaced by GNU's own `argmatch` prefix matching (`argmatch` below), since
// `date -Idate`, `-Id`, `-Isec` are all valid and `--rfc-3339=` is an ambiguous empty value;
// `--help`/`--version` long-only flags, because GNU has no `-h`/`-V`; and `Append` on every
// option GNU can see more than once, so `parse()` can walk them in argv order the way
// `main()`'s `getopt_long` loop does (glibc keeps the last value of a repeated option, which
// is what `last()` does).
//
// Added after measuring GNU: the same `allow_hyphen_values(true)` on `-f` and `-r` as
// upstream has on `-d` and `-s`, because glibc takes the next word as the argument of a
// required-argument option whatever it looks like (`date -f --help` opens a file named
// `--help`).

/// Option ids, in GNU's `long_options` order (date.c:87-101).
mod options {
    pub const DATE: &str = "date";
    pub const DEBUG: &str = "debug";
    pub const FILE: &str = "file";
    pub const ISO_8601: &str = "iso-8601";
    pub const REFERENCE: &str = "reference";
    pub const RESOLUTION: &str = "resolution";
    pub const RFC_EMAIL: &str = "rfc-email";
    pub const RFC_3339: &str = "rfc-3339";
    pub const SET: &str = "set";
    pub const UNIVERSAL: &str = "universal";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
    pub const FORMAT: &str = "format";
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// What to print, and how: the whole of GNU `main()` after its option loop.
#[derive(Clone, Debug, PartialEq)]
pub enum DateArgs {
    /// `--help` / `--version`: printed, exit 0, nothing else is looked at.
    Display(Display),
    /// A date to print.
    Print(Box<Print>),
    /// The two forms that set the clock: `-s STRING`, and GNU's second usage line,
    /// `[MMDDhhmm[[CC]YY][.ss]]` as a bare operand (date.c:586-600). They are the card's
    /// §5 row 4 — `date.set_clock`, `Resource::Clock` — and `run()` refuses them until the
    /// core has a clock API (CONTRACT_REQUEST.md §1), the way it would refuse any other
    /// service the platform cannot provide.
    SetClock(Box<SetClock>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Print {
    pub when: When,
    pub format: Format,
    pub utc: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SetClock {
    /// The text of the new clock: `-s`'s STRING, or the bare POSIX-shaped operand.
    pub string: OsString,
    /// True for the bare operand: it is read as `[MMDDhhmm[[CC]YY][.ss]]`
    /// (`gnulib/posixtm.c`), not as a `-d` string, and GNU reaches it only when no
    /// date-specifying option is present.
    pub posix_operand: bool,
    pub utc: bool,
}

/// Where the instant comes from (spec card §5: `-r` and `-f` name a file, the rest do
/// not).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum When {
    Now,
    Date(OsString),
    File(OsString),
    Reference(OsString),
}

/// How the instant is written, as the bytes between `+` and the newline.
///
/// `run()` hands them to the core's `gnu::format_gnu_time`, which takes a `str`; a format
/// that is not valid UTF-8 goes through `crate::bytes`, which maps each invalid byte to a
/// code point of its own and back, so no byte is ever dropped or replaced (04 §7 forbids
/// the lossy conversion).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Format {
    /// Plain `date`: `DEFAULT_FORMAT`.
    Default,
    Iso(Iso8601Format),
    Rfc5322,
    Rfc3339(Rfc3339Format),
    Custom(Vec<u8>),
}

impl Format {
    /// The `strftime` format asked for. GNU applies `adjust_resolution` to the format it
    /// ends up with, whatever it is (date.c:666); its own tables contain no `%-N`, so
    /// `parse()` applies it to the `+FORMAT` text alone and `strftime()` stays the table.
    pub fn strftime(&self) -> &[u8] {
        match self {
            Format::Default => DEFAULT_FORMAT.as_bytes(),
            Format::Iso(f) => iso_8601_format(*f).as_bytes(),
            Format::Rfc5322 => RFC_EMAIL_FORMAT.as_bytes(),
            Format::Rfc3339(f) => rfc_3339_format(*f).as_bytes(),
            Format::Custom(s) => s,
        }
    }
}

/// A flag that is not `--help`/`--version`: `Count`, so `parse()` sees each occurrence the
/// way GNU's loop does — `date -R -R` is "multiple output formats specified" (date.c:498-501).
fn count(id: &'static str, short: Option<char>, long: &'static str, help: &'static str) -> Arg {
    let mut a = Arg::new(id).long(long).action(ArgAction::Count).help(help);
    if let Some(c) = short {
        a = a.short(c);
    }
    a
}

fn flag(id: &'static str, short: Option<char>, long: &'static str, help: &'static str) -> Arg {
    let mut a = Arg::new(id)
        .long(long)
        .action(ArgAction::SetTrue)
        .help(help);
    if let Some(c) = short {
        a = a.short(c);
    }
    a
}

/// A required-argument option, as `Append` so that `parse()` sees every occurrence.
fn val(
    id: &'static str,
    short: Option<char>,
    long: &'static str,
    value: &'static str,
    help: &'static str,
) -> Arg {
    let mut a = Arg::new(id)
        .long(long)
        .value_name(value)
        .action(ArgAction::Append)
        .allow_hyphen_values(true)
        .value_parser(value_parser!(OsString))
        .help(help);
    if let Some(c) = short {
        a = a.short(c);
    }
    a
}

pub fn command() -> clap::Command {
    clap::Command::new("date")
        .override_usage(concat!(
            "date [OPTION]... [+FORMAT]\n",
            "  or:  date [-u|--utc|--universal] [MMDDhhmm[[CC]YY][.ss]]"
        ))
        .about("display or set the date and time")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .infer_long_args(true)
        .arg(val(
            options::DATE,
            Some('d'),
            "date",
            "STRING",
            "display time described by STRING, not 'now'",
        ))
        .arg(flag(
            options::DEBUG,
            None,
            "debug",
            concat!(
                "annotate the parsed date,\n",
                "                             and warn about questionable usage to stderr"
            ),
        ))
        .arg(val(
            options::FILE,
            Some('f'),
            "file",
            "DATEFILE",
            "like --date; once for each line of DATEFILE",
        ))
        .arg(
            Arg::new(options::ISO_8601)
                .short('I')
                .long("iso-8601")
                .value_name("FMT")
                .action(ArgAction::Append)
                // glibc's `I::`: the value is the rest of the cluster (`-Iseconds`), never
                // the next word. The core rewrites such clusters for the short options an
                // applet lists in `INLINE_SHORT_VALUES` (api-0.45); `require_equals` keeps
                // clap from taking a following word instead.
                .num_args(0..=1)
                .require_equals(true)
                .default_missing_value("date")
                .value_parser(value_parser!(OsString))
                .help(concat!(
                    "output date/time in ISO 8601 format.\n",
                    "                               FMT='date' for date only (the default),\n",
                    "                               'hours', 'minutes', 'seconds', or 'ns'\n",
                    "                               for date and time to the indicated precision.\n",
                    "                               Example: 2006-08-14T02:34:56-06:00"
                )),
        )
        // GNU's table puts `reference` here, between `iso-8601` and `resolution`
        // (date.c:87-101), which is what makes `date --r` list the options in glibc's order.
        .arg(val(
            options::REFERENCE,
            Some('r'),
            "reference",
            "FILE",
            "display the last modification time of FILE",
        ))
        .arg(flag(
            options::RESOLUTION,
            None,
            "resolution",
            concat!(
                "output the available resolution of timestamps\n",
                "                               Example: 0.000000001"
            ),
        ))
        .arg(
            count(
                options::RFC_EMAIL,
                Some('R'),
                "rfc-email",
                concat!(
                    "output date and time in RFC 5322 format.\n",
                    "                               Example: Mon, 14 Aug 2006 02:34:56 -0600"
                ),
            )
            // GNU's `long_options` has these three, all meaning `-R` (date.c:95-97).
            .alias("rfc-822")
            .alias("rfc-2822"),
        )
        .arg(
            Arg::new(options::RFC_3339)
                .long("rfc-3339")
                .value_name("FMT")
                .action(ArgAction::Append)
                .value_parser(value_parser!(OsString))
                .help(concat!(
                    "output date/time in RFC 3339 format.\n",
                    "                               FMT='date', 'seconds', or 'ns'\n",
                    "                               for date and time to the indicated precision.\n",
                    "                               Example: 2006-08-14 02:34:56-06:00"
                )),
        )
        .arg(val(
            options::SET,
            Some('s'),
            "set",
            "STRING",
            "set time described by STRING",
        ))
        .arg(
            count(
                options::UNIVERSAL,
                Some('u'),
                "universal",
                "print or set Coordinated Universal Time (UTC)",
            )
            .visible_alias("utc")
            .alias("uct"),
        )
        .arg(flag(
            options::HELP,
            None,
            "help",
            "display this help and exit",
        ))
        .arg(flag(
            options::VERSION,
            None,
            "version",
            "output version information and exit",
        ))
        .arg(
            Arg::new(options::FORMAT)
                .num_args(0..)
                .action(ArgAction::Append)
                .value_parser(value_parser!(OsString)),
        )
}

/// GNU 9.4's own `date --help` body, byte for byte (recorded from the reference with
/// `cargo xtask gnu-run date -- --help`). It is what `--help` prints, which is also why
/// `--help` can be a gnu-diff row: the option rows, the `%`-directive table and the
/// `Examples:` block are the reference's, including `--debug` and `--resolution`, which are
/// listed here and refused (card §3). `--version` is gvnix's (`version_text`), as in every
/// other applet (NOTES.md, "Deliberate deviations", 3).
const HELP: &str = r#"Usage: date [OPTION]... [+FORMAT]
  or:  date [-u|--utc|--universal] [MMDDhhmm[[CC]YY][.ss]]
Display date and time in the given FORMAT.
With -s, or with [MMDDhhmm[[CC]YY][.ss]], set the date and time.

Mandatory arguments to long options are mandatory for short options too.
  -d, --date=STRING          display time described by STRING, not 'now'
      --debug                annotate the parsed date,
                              and warn about questionable usage to stderr
  -f, --file=DATEFILE        like --date; once for each line of DATEFILE
  -I[FMT], --iso-8601[=FMT]  output date/time in ISO 8601 format.
                               FMT='date' for date only (the default),
                               'hours', 'minutes', 'seconds', or 'ns'
                               for date and time to the indicated precision.
                               Example: 2006-08-14T02:34:56-06:00
  --resolution               output the available resolution of timestamps
                               Example: 0.000000001
  -R, --rfc-email            output date and time in RFC 5322 format.
                               Example: Mon, 14 Aug 2006 02:34:56 -0600
      --rfc-3339=FMT         output date/time in RFC 3339 format.
                               FMT='date', 'seconds', or 'ns'
                               for date and time to the indicated precision.
                               Example: 2006-08-14 02:34:56-06:00
  -r, --reference=FILE       display the last modification time of FILE
  -s, --set=STRING           set time described by STRING
  -u, --utc, --universal     print or set Coordinated Universal Time (UTC)
      --help        display this help and exit
      --version     output version information and exit

All options that specify the date to display are mutually exclusive.
I.e.: --date, --file, --reference, --resolution.

FORMAT controls the output.  Interpreted sequences are:

  %%   a literal %
  %a   locale's abbreviated weekday name (e.g., Sun)
  %A   locale's full weekday name (e.g., Sunday)
  %b   locale's abbreviated month name (e.g., Jan)
  %B   locale's full month name (e.g., January)
  %c   locale's date and time (e.g., Thu Mar  3 23:05:25 2005)
  %C   century; like %Y, except omit last two digits (e.g., 20)
  %d   day of month (e.g., 01)
  %D   date; same as %m/%d/%y
  %e   day of month, space padded; same as %_d
  %F   full date; like %+4Y-%m-%d
  %g   last two digits of year of ISO week number (see %G)
  %G   year of ISO week number (see %V); normally useful only with %V
  %h   same as %b
  %H   hour (00..23)
  %I   hour (01..12)
  %j   day of year (001..366)
  %k   hour, space padded ( 0..23); same as %_H
  %l   hour, space padded ( 1..12); same as %_I
  %m   month (01..12)
  %M   minute (00..59)
  %n   a newline
  %N   nanoseconds (000000000..999999999)
  %p   locale's equivalent of either AM or PM; blank if not known
  %P   like %p, but lower case
  %q   quarter of year (1..4)
  %r   locale's 12-hour clock time (e.g., 11:11:04 PM)
  %R   24-hour hour and minute; same as %H:%M
  %s   seconds since the Epoch (1970-01-01 00:00 UTC)
  %S   second (00..60)
  %t   a tab
  %T   time; same as %H:%M:%S
  %u   day of week (1..7); 1 is Monday
  %U   week number of year, with Sunday as first day of week (00..53)
  %V   ISO week number, with Monday as first day of week (01..53)
  %w   day of week (0..6); 0 is Sunday
  %W   week number of year, with Monday as first day of week (00..53)
  %x   locale's date representation (e.g., 12/31/99)
  %X   locale's time representation (e.g., 23:13:48)
  %y   last two digits of year (00..99)
  %Y   year
  %z   +hhmm numeric time zone (e.g., -0400)
  %:z  +hh:mm numeric time zone (e.g., -04:00)
  %::z  +hh:mm:ss numeric time zone (e.g., -04:00:00)
  %:::z  numeric time zone with : to necessary precision (e.g., -04, +05:30)
  %Z   alphabetic time zone abbreviation (e.g., EDT)

By default, date pads numeric fields with zeroes.
The following optional flags may follow '%':

  -  (hyphen) do not pad the field
  _  (underscore) pad with spaces
  0  (zero) pad with zeros
  +  pad with zeros, and put '+' before future years with >4 digits
  ^  use upper case if possible
  #  use opposite case if possible

After any flags comes an optional field width, as a decimal number;
then an optional modifier, which is either
E to use the locale's alternate representations if available, or
O to use the locale's alternate numeric symbols if available.

Examples:
Convert seconds since the Epoch (1970-01-01 UTC) to a date
  $ date --date='@2147483647'

Show the time on the west coast of the US (use tzselect(1) to find TZ)
  $ TZ='America/Los_Angeles' date

Show the local time for 9AM next Friday on the west coast of the US
  $ date --date='TZ="America/Los_Angeles" 09:00 next Fri'

GNU coreutils online help: <https://www.gnu.org/software/coreutils/>
Report any translation bugs to <https://translationproject.org/team/>
Full documentation <https://www.gnu.org/software/coreutils/date>
or available locally via: info '(coreutils) date invocation'
"#;

/// The text of `date --help` (stdout, exit 0): GNU's, so the two agree byte for byte
/// (G11 asks that every in-scope option is listed; `HELP` lists all of them as 9.4 does).
pub fn help_text() -> String {
    HELP.to_string()
}

/// The text of `date --version` (stdout, exit 0). GNU prints its package and copyright;
/// gvnix names itself, as the `uname`, `sleep` and `echo` applets do.
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Date as gvnix_applet_api::AppletImpl>::META)
}

// ---------------------------------------------------------------------------------
// GNU's `argmatch` for the two FMT values (date.c:58-70; gnulib lib/argmatch.c)
// ---------------------------------------------------------------------------------

/// GNU's `time_spec_string`, in the order its diagnostics list it (date.c:58-63).
const ISO_8601_NAMES: &[(&str, Iso8601Format)] = &[
    ("hours", Iso8601Format::Hours),
    ("minutes", Iso8601Format::Minutes),
    ("date", Iso8601Format::Date),
    ("seconds", Iso8601Format::Seconds),
    ("ns", Iso8601Format::Ns),
];

/// The same for `--rfc-3339`: `time_spec_string + 2` (date.c:449-450).
const RFC_3339_NAMES: &[(&str, Rfc3339Format)] = &[
    ("date", Rfc3339Format::Date),
    ("seconds", Rfc3339Format::Seconds),
    ("ns", Rfc3339Format::Ns),
];

/// `XARGMATCH`: an exact name, else a unique prefix of one, else GNU's diagnostic.
///
/// The measurement that says this is needed and `possible_values` is not:
/// `cargo xtask gnu-run date -- -u -Isec` prints `2026-01-01T00:00:00+00:00`, and
/// `cargo xtask gnu-run date -- --rfc-3339=` reports
/// `date: ambiguous argument ‘’ for ‘--rfc-3339’`. gnulib's `argmatch_lookup` first
/// looks for an exact match, then counts the candidates the value is a prefix of: one
/// wins, none is "invalid argument", several is "ambiguous argument" — both followed by
/// the whole table ("Valid arguments are:") and `usage (EXIT_FAILURE)`, so the "Try"
/// line and status 1.
fn argmatch<T: Copy>(names: &[(&str, T)], opt: &str, value: &OsStr) -> Result<T, UsageError> {
    if let Some((_, v)) = names.iter().find(|(n, _)| OsStr::new(*n) == value) {
        return Ok(*v);
    }
    let matches: Vec<&(&str, T)> = names
        .iter()
        .filter(|(n, _)| n.as_bytes().starts_with(value.as_encoded_bytes()))
        .collect();
    if matches.len() == 1 {
        return Ok(matches[0].1);
    }
    let kind = if matches.is_empty() {
        "invalid"
    } else {
        "ambiguous"
    };
    // GNU's `argmatch_invalid` prints the whole table in its own order, whether the value
    // matched nothing or several (measured: `date -Ix`, `date --rfc-3339=nov`).
    let list = names
        .iter()
        .map(|(n, _)| format!("  - {}", quote_arg(n)))
        .collect::<Vec<_>>()
        .join("\n");
    Err(UsageError::new(format!(
        "{kind} argument {} for {}\nValid arguments are:\n{list}",
        quote_name(value, QuoteStyle::Locale),
        quote_arg(opt)
    )))
}

// ---------------------------------------------------------------------------------
// GNU's `adjust_resolution` (date.c:311-329)
// ---------------------------------------------------------------------------------

/// The width GNU's `res_width (gettime_res ())` yields on the pilot's platforms: Linux's
/// `CLOCK_REALTIME` resolves to 1 ns, so `%-N` becomes `%9N`. The core has no
/// `clock_getres` (CONTRACT_REQUEST.md §2); GNU's own `--resolution` prints
/// `0.000000001` in the reference container, which is the same answer.
pub const NANOSECOND_DIGITS: u8 = 9;

/// Rewrites each `%-N` in a format to `%9N`, walking it byte by byte exactly as GNU's
/// `adjust_resolution` does (date.c:315-322): a `%` whose next two bytes are `-N` has its
/// `-` replaced by the resolution digit; `%%` is stepped over, so it cannot start a
/// conversion. `%_N`, `%-5N` and a `-N` that is not preceded by a bare `%` are left
/// alone, as GNU leaves them. The walk is on bytes, as GNU's is, so a format that is not
/// valid UTF-8 is rewritten the same way.
///
// upstream: none — uutils' date asks jiff for the nanoseconds and has no equivalent.
// This is GNU's algorithm, from the source quoted above.
pub fn adjust_resolution(fmt: &[u8]) -> Vec<u8> {
    if !fmt.windows(3).any(|w| w == b"%-N") {
        return fmt.to_vec();
    }
    let mut out = Vec::with_capacity(fmt.len());
    let mut i = 0usize;
    while i < fmt.len() {
        if fmt[i] == b'%' {
            if i + 2 < fmt.len() && fmt[i + 1] == b'-' && fmt[i + 2] == b'N' {
                out.push(b'%');
                out.push(b'0' + NANOSECOND_DIGITS);
                i += 2; // the `N` is copied by the next round, as GNU leaves it
            } else {
                out.push(b'%');
                i += 1;
                if i < fmt.len() && fmt[i] == b'%' {
                    out.push(b'%'); // `%%`: the next `%` is not a conversion
                    i += 1;
                }
            }
        } else {
            out.push(fmt[i]);
            i += 1;
        }
    }
    out
}

// ---------------------------------------------------------------------------------
// parse
// ---------------------------------------------------------------------------------

/// The last value of a repeated option, which is what glibc keeps.
fn last(m: &ArgMatches, id: &str) -> Option<OsString> {
    m.get_many::<OsString>(id)
        .and_then(|mut v| v.next_back())
        .cloned()
}

/// The occurrences of one option with the argv position each was written at, in that
/// order: enough to walk several options in the order the user wrote them, as
/// `getopt_long` does. A flag yields `(position, None)`.
fn at(m: &ArgMatches, id: &'static str, kind: u8) -> Vec<(usize, Option<OsString>)> {
    // kind: 0 a value-taking option, 1 a counted flag, 2 a plain flag.
    let idx: Vec<usize> = match m.indices_of(id) {
        None => return Vec::new(),
        Some(v) => v.collect(),
    };
    let vals: Vec<OsString> = match kind {
        0 => match m.get_many::<OsString>(id) {
            None => Vec::new(),
            Some(v) => v.cloned().collect(),
        },
        // A flag has no values, and clap records a default occurrence for a flag that was
        // never given: only the ones it was given matter.
        2 if !m.get_flag(id) => return Vec::new(),
        _ => Vec::new(),
    };
    // clap keeps one position for a counted flag; the two occurrences are consecutive as
    // far as the options that matter are concerned: any second `-R` is a second output
    // format, whatever stands between them.
    let idx: Vec<usize> = match kind {
        1 => match idx.first() {
            Some(k) => vec![*k; usize::from(m.get_count(id))],
            None => Vec::new(),
        },
        _ => idx,
    };
    idx.into_iter()
        .enumerate()
        .map(|(i, k)| (k, vals.get(i).cloned()))
        .collect()
}

pub fn parse(m: &clap::ArgMatches, c: &ParseCtx) -> Result<DateArgs, UsageError> {
    use options::*;
    let utc = m.get_count(UNIVERSAL) > 0;
    // The zone a date string in this invocation is read in — the same one `run::zone` uses,
    // because date.c:484-490 installs `TZ=UTC0` for `-u` before it parses anything. The zone
    // decides only how a string is *read* here (a `TZ="…"` prefix inside it resolves against
    // that zone's `TZDIR`); it cannot turn a form the parser refuses into one it accepts.
    let tz = if utc { Tz::utc() } else { c.tz() };

    // 1. The options that choose an output format, in argv order: GNU's loop reports an
    // `argmatch` failure or "multiple output formats" at the position of the option that
    // caused it, before it looks at anything else (date.c:420-503).
    let mut forms: Vec<(usize, Option<OsString>, u8)> = Vec::new();
    for (id, k, kind) in [
        (ISO_8601, 0u8, 0),
        (RFC_3339, 1, 0),
        (RFC_EMAIL, 2, 1),
        (HELP, 3, 2),
        (VERSION, 4, 2),
    ] {
        forms.extend(at(m, id, kind).into_iter().map(|(i, v)| (i, v, k)));
    }
    forms.sort_by_key(|f| f.0);
    let mut format: Option<Format> = None;
    for (_, value, kind) in &forms {
        match *kind {
            3 | 4 => {
                // `--help`/`--version` end option processing; the core has already left
                // everything after them out of the matches (api-0.4).
                return Ok(DateArgs::Display(if *kind == 3 {
                    Display::Help
                } else {
                    Display::Version
                }));
            }
            0 => {
                let f = match value {
                    None => Iso8601Format::Date, // `-I` and `--iso-8601` alone
                    Some(v) => argmatch(ISO_8601_NAMES, "--iso-8601", v)?,
                };
                set_format(&mut format, Format::Iso(f))?;
            }
            1 => {
                // A required-argument option: clap always gives one; `--rfc-3339=` is the
                // empty value GNU calls ambiguous.
                let v = value.clone().unwrap_or_default();
                let f = argmatch(RFC_3339_NAMES, "--rfc-3339", &v)?;
                set_format(&mut format, Format::Rfc3339(f))?;
            }
            _ => set_format(&mut format, Format::Rfc5322)?,
        }
    }

    // 2. Refused options (spec card §3; `--resolution` see CONTRACT_REQUEST.md §2). GNU's
    // loop takes them in argv order, but they can only *refuse*, so the order between
    // them and the format options is the order of the arguments, which step 1 already
    // kept: an argument that is refused is reported before one that follows it.
    if m.get_flag(RESOLUTION) {
        return Err(UsageError::unsupported("--resolution"));
    }
    if m.get_flag(DEBUG) {
        return Err(UsageError::unsupported("--debug"));
    }

    // 3. The date-source options and the two mutual-exclusion checks (date.c:506-521).
    let date = last(m, DATE);
    let file = last(m, FILE);
    let reference = last(m, REFERENCE);
    let set = last(m, SET);
    let specified = [date.is_some(), file.is_some(), reference.is_some()]
        .into_iter()
        .filter(|b| *b)
        .count();
    if specified > 1 {
        return Err(UsageError::new(
            "the options to specify dates for printing are mutually exclusive",
        ));
    }
    if set.is_some() && specified > 0 {
        return Err(UsageError::new(
            "the options to print and set the time may not be used together",
        ));
    }

    // 4. The operands (date.c:534-552). GNU names the second extra operand, then reads a
    // leading `+` as the format — and reports "multiple output formats" if one is already
    // set — before it rejects an operand that lacks the `+`.
    let operands: Vec<OsString> = m
        .get_many::<OsString>(FORMAT)
        .into_iter()
        .flatten()
        .cloned()
        .collect();
    if operands.len() > 1 {
        return Err(UsageError::new(format!(
            "extra operand {}",
            quote_name(&operands[1], QuoteStyle::Locale)
        )));
    }
    let operand = operands.into_iter().next();
    if let Some(op) = &operand
        && let Some(rest) = op.as_encoded_bytes().strip_prefix(b"+")
    {
        set_format(&mut format, Format::Custom(adjust_resolution(rest)))?;
    }

    // 5. What the invocation is.
    let when = match (date, file, reference) {
        (Some(d), _, _) => When::Date(d),
        (_, Some(f), _) => When::File(f),
        (_, _, Some(r)) => When::Reference(r),
        _ => When::Now,
    };
    if let Some(op) = &operand
        && !op.as_encoded_bytes().starts_with(b"+")
    {
        if set.is_some() || specified > 0 {
            // date.c:543-550.
            return Err(UsageError::new(format!(
                "the argument {} lacks a leading '+';\n\
                 when using an option to specify date(s), any non-option\n\
                 argument must be a format string beginning with '+'",
                quote_name(op, QuoteStyle::Locale)
            )));
        }
        // date.c:586-600: the second usage line, `[MMDDhhmm[[CC]YY][.ss]]`.
        reject_unsupported_date_form(op, tz)?;
        return Ok(DateArgs::SetClock(Box::new(SetClock {
            string: op.clone(),
            posix_operand: true,
            utc,
        })));
    }
    if let Some(s) = &set {
        reject_unsupported_date_form(s, tz)?;
    }
    if let When::Date(d) = &when {
        reject_unsupported_date_form(d, tz)?;
    }
    if let Some(s) = set {
        return Ok(DateArgs::SetClock(Box::new(SetClock {
            string: s,
            posix_operand: false,
            utc,
        })));
    }
    Ok(DateArgs::Print(Box::new(Print {
        when,
        format: format.unwrap_or(Format::Default),
        utc,
    })))
}

/// A date string the core's parser calls `Unsupported` is a refusal, not a run-time error:
/// `docs/04-linkage-contract.md:341` (the `parse_gnu_date` row of the Helpers table) says
/// "anything else → `GnuParseError::Unsupported` (map it to `UsageError::unsupported`)", and
/// spec card §3 puts "free-form `-d` strings beyond the `parse_gnu_date` pilot subset" out of
/// scope. `now` cannot change that verdict — it comes from the lexer — so `0` is enough to
/// ask; the zone is passed because a `TZ="…"` prefix is read (api-0.92), not refused: it is in
/// scope, so it must not be answered with "not supported by gvnix yet".
///
/// Two things are deliberately not covered here. A string that is not valid UTF-8 is left to
/// `run`, which reports the reference's `invalid date` for it (measured: `date -d "$(printf
/// 'a\377b')"` → `invalid date ‘a\377b’`). And a `-f` line cannot be a usage error at all: the
/// file is read while the run is going on, and GNU reports a bad line and carries on
/// (`batch_convert`, date.c:360-382) — those stay error records from `run` (golden case
/// `date-f-bad-form`). NOTES.md, "Known differences from GNU", 3.
fn reject_unsupported_date_form(s: &OsStr, tz: Tz) -> Result<(), UsageError> {
    let Ok(text) = std::str::from_utf8(s.as_encoded_bytes()) else {
        return Ok(());
    };
    let now = gnu::Timestamp { secs: 0, nanos: 0 };
    if matches!(
        parse_gnu_date_zoned(text, now, tz),
        Err(GnuParseError::Unsupported)
    ) {
        return Err(UsageError::unsupported(&format!("-d {text}")));
    }
    Ok(())
}

/// `if (format) error (EXIT_FAILURE, 0, "multiple output formats specified")`
/// (date.c:498-501): a plain `die`, so no "Try" line, and status 1 — measured with
/// `cargo xtask gnu-run date -- -I -R`.
fn set_format(slot: &mut Option<Format>, f: Format) -> Result<(), UsageError> {
    if slot.is_some() {
        return Err(UsageError::fatal("multiple output formats specified", 1));
    }
    *slot = Some(f);
    Ok(())
}

/// The matches the core would hand `parse()` for these arguments: its option table
/// rewrite of `-I<rest>` clusters (api-0.45), then clap.
#[cfg(test)]
pub(crate) fn matches_for(args: &[&str]) -> ArgMatches {
    let cmd = command();
    let argv: Vec<OsString> = std::iter::once("date")
        .chain(args.iter().copied())
        .map(OsString::from)
        .collect();
    let argv = gvnix_applet_api::getopt::OptTable::new(&cmd).inline_optional_shorts(&argv, &['I']);
    cmd.try_get_matches_from(argv)
        .unwrap_or_else(|e| panic!("clap must accept {args:?}: {e}"))
}

#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "date".into(),
        args: args.iter().map(OsString::from).collect(),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> DateArgs {
        parse(&matches_for(args), &ctx_for(args)).expect("parse")
    }

    fn err(args: &[&str]) -> UsageError {
        match parse(&matches_for(args), &ctx_for(args)) {
            Ok(a) => panic!("{args:?} → {a:?}"),
            Err(e) => e,
        }
    }

    fn print(args: &[&str]) -> Print {
        match p(args) {
            DateArgs::Print(pl) => *pl,
            other => panic!("{args:?} → {other:?}"),
        }
    }

    /// Every in-scope flag alone, and the shapes glibc accepts for a value.
    #[test]
    fn every_flag_alone() {
        assert_eq!(
            p(&[]),
            DateArgs::Print(Box::new(Print {
                when: When::Now,
                format: Format::Default,
                utc: false
            }))
        );
        assert!(print(&["-u"]).utc);
        assert!(print(&["--utc"]).utc);
        assert!(print(&["--universal"]).utc);
        assert!(print(&["--uct"]).utc);
        assert_eq!(
            print(&["-d", "2020-01-01"]).when,
            When::Date("2020-01-01".into())
        );
        assert_eq!(
            print(&["--date=2020-01-01"]).when,
            When::Date("2020-01-01".into())
        );
        assert_eq!(
            print(&["--date", "2020-01-01"]).when,
            When::Date("2020-01-01".into())
        );
        assert_eq!(print(&["-f", "df"]).when, When::File("df".into()));
        assert_eq!(print(&["--file=-"]).when, When::File("-".into()));
        assert_eq!(print(&["-r", "f"]).when, When::Reference("f".into()));
        assert_eq!(
            print(&["--reference", "f"]).when,
            When::Reference("f".into())
        );
        assert_eq!(print(&["+%Y"]).format, Format::Custom(b"%Y".to_vec()));
        assert_eq!(print(&["-I"]).format, Format::Iso(Iso8601Format::Date));
        assert_eq!(
            print(&["--iso-8601"]).format,
            Format::Iso(Iso8601Format::Date)
        );
        for (v, f) in [
            ("date", Iso8601Format::Date),
            ("hours", Iso8601Format::Hours),
            ("minutes", Iso8601Format::Minutes),
            ("seconds", Iso8601Format::Seconds),
            ("ns", Iso8601Format::Ns),
        ] {
            assert_eq!(print(&[&format!("-I{v}")]).format, Format::Iso(f), "{v}");
            assert_eq!(
                print(&[&format!("--iso-8601={v}")]).format,
                Format::Iso(f),
                "{v}"
            );
        }
        assert_eq!(print(&["-R"]).format, Format::Rfc5322);
        assert_eq!(print(&["--rfc-email"]).format, Format::Rfc5322);
        assert_eq!(print(&["--rfc-822"]).format, Format::Rfc5322);
        assert_eq!(print(&["--rfc-2822"]).format, Format::Rfc5322);
        for (v, f) in [
            ("date", Rfc3339Format::Date),
            ("seconds", Rfc3339Format::Seconds),
            ("ns", Rfc3339Format::Ns),
        ] {
            assert_eq!(
                print(&[&format!("--rfc-3339={v}")]).format,
                Format::Rfc3339(f),
                "{v}"
            );
        }
    }

    /// glibc takes the next word as the argument of a required-argument option even when
    /// it looks like an option (`date -f --help` opens `--help`); measured with
    /// `cargo xtask gnu-run date -- -f --help`.
    #[test]
    fn hyphen_values_of_the_value_taking_options() {
        assert_eq!(print(&["-d", "--utc"]).when, When::Date("--utc".into()));
        assert_eq!(print(&["-f", "--help"]).when, When::File("--help".into()));
        assert_eq!(
            print(&["-r", "--help"]).when,
            When::Reference("--help".into())
        );
        assert_eq!(
            p(&["-s", "--utc"]),
            DateArgs::SetClock(Box::new(SetClock {
                string: "--utc".into(),
                posix_operand: false,
                utc: false
            }))
        );
    }

    /// Clusters and abbreviations: `-uR`, `-uI`, `--uni`.
    #[test]
    fn clusters_and_abbreviations() {
        let a = print(&["-uR"]);
        assert!(a.utc && a.format == Format::Rfc5322);
        let a = print(&["-uI"]);
        assert!(a.utc && a.format == Format::Iso(Iso8601Format::Date));
        assert_eq!(print(&["--uni"]).format, Format::Default);
        assert!(print(&["--uni"]).utc);
        // `-I` inside a cluster takes the rest of it as its value, as glibc's `I::` does.
        assert_eq!(
            print(&["-uIsec"]).format,
            Format::Iso(Iso8601Format::Seconds)
        );
    }

    /// `--` ends option parsing; the rest are operands.
    #[test]
    fn end_of_options() {
        assert_eq!(print(&["--", "+%Y"]).format, Format::Custom("%Y".into()));
        assert_eq!(
            p(&["--", "-u"]),
            DateArgs::SetClock(Box::new(SetClock {
                string: "-u".into(),
                posix_operand: true,
                utc: false
            }))
        );
    }

    /// The two `FMT` tables accept unique prefixes and reject everything else the way
    /// gnulib's `argmatch` does — all measured with `cargo xtask gnu-run date`.
    #[test]
    fn argmatch_of_the_fmt_values() {
        assert_eq!(print(&["-Id"]).format, Format::Iso(Iso8601Format::Date));
        assert_eq!(
            print(&["-Isec"]).format,
            Format::Iso(Iso8601Format::Seconds)
        );
        assert_eq!(print(&["-In"]).format, Format::Iso(Iso8601Format::Ns));
        assert_eq!(
            print(&["--rfc-3339=se"]).format,
            Format::Rfc3339(Rfc3339Format::Seconds)
        );
        // `date -Ix`: invalid, with the whole table, and the exit status 1 of `usage`.
        let e = err(&["-Ix"]);
        assert!(e.hint);
        assert_eq!(e.code, None); // the applet's USAGE_EXIT (1), as GNU's `usage()` uses
        assert_eq!(
            e.message,
            "invalid argument ‘x’ for ‘--iso-8601’\nValid arguments are:\n  \
             - ‘hours’\n  - ‘minutes’\n  - ‘date’\n  - ‘seconds’\n  - ‘ns’"
        );
        // An empty or ambiguous value is "ambiguous argument"; `--rfc-3339` has a shorter
        // table (date.c:449-450).
        let e = err(&["--rfc-3339="]);
        assert_eq!(
            e.message,
            "ambiguous argument ‘’ for ‘--rfc-3339’\nValid arguments are:\n  \
             - ‘date’\n  - ‘seconds’\n  - ‘ns’"
        );
        // glibc's `I=x` passes the value `=x`, not `x` (`date -I=hours`, measured).
        let e = err(&["-I=hours"]);
        assert!(e.message.starts_with("invalid argument ‘=hours’"), "{e}");
        // A value with an invalid byte never matches a name.
        let e = err(&["-I\u{fffd}"]);
        assert!(e.message.starts_with("invalid argument"), "{e}");
    }

    /// The order of the two format errors, and the "multiple output formats" of the
    /// `+FORMAT` operand (date.c:538-541).
    #[test]
    fn one_output_format_only() {
        for args in [
            ["-I", "-R"].as_slice(),
            ["-R", "--rfc-3339=date"].as_slice(),
            ["-R", "-R"].as_slice(),
            ["-I", "-Ihours"].as_slice(),
            ["-R", "+%Y"].as_slice(),
            ["--rfc-3339=date", "+%Y"].as_slice(),
            ["-I", "x", "y"].as_slice(), // two operands: the extra-operand error first
        ] {
            let e = err(args);
            if args[0] == "-I" && args[1] == "x" {
                assert_eq!(e.message, "extra operand ‘y’", "{args:?}");
            } else {
                assert_eq!(e.message, "multiple output formats specified", "{args:?}");
                assert_eq!(e.code, Some(1));
                assert!(!e.hint, "{args:?}: GNU prints no Try line here");
            }
        }
        // The bad `FMT` is reported where it stands, before the multiple-format check
        // that follows it: `date --rfc-3339=x --iso-8601=y` is the `--rfc-3339` message.
        let e = err(&["--rfc-3339=x", "--iso-8601=y"]);
        assert!(e.message.contains("--rfc-3339"), "{e}");
    }

    /// The mutually exclusive options (date.c:506-521), GNU's wording and status 1.
    #[test]
    fn date_options_are_mutually_exclusive() {
        for args in [
            ["-d", "x", "-f", "y"].as_slice(),
            ["-f", "y", "-r", "z"].as_slice(),
            ["-d", "x", "-r", "z"].as_slice(),
            ["-d", "x", "-d", "y", "-r", "z"].as_slice(),
        ] {
            assert_eq!(
                err(args).message,
                "the options to specify dates for printing are mutually exclusive",
                "{args:?}"
            );
        }
        for args in [
            ["-s", "x", "-d", "y"].as_slice(),
            ["-d", "y", "-s", "x"].as_slice(),
            ["-s", "x", "-r", "y"].as_slice(),
        ] {
            assert_eq!(
                err(args).message,
                "the options to print and set the time may not be used together",
                "{args:?}"
            );
        }
        // A repeated `-d`, `-f`, `-r` or `-s` keeps the last value, as glibc does.
        assert_eq!(print(&["-d", "a", "-d", "b"]).when, When::Date("b".into()));
        assert_eq!(print(&["-f", "a", "-f", "b"]).when, When::File("b".into()));
        assert_eq!(
            print(&["-r", "a", "-r", "b"]).when,
            When::Reference("b".into())
        );
    }

    /// A second operand, and an operand that lacks the `+` (date.c:534-552).
    #[test]
    fn operand_errors() {
        assert_eq!(err(&["a", "b"]).message, "extra operand ‘b’");
        assert_eq!(err(&["+a", "+b"]).message, "extra operand ‘+b’");
        assert_eq!(err(&["a", "b c"]).message, "extra operand ‘b c’");
        let e = err(&["-d", "x", "y"]);
        // GNU's own text has a semicolon after the `'+'` (date.c:546-549); the recorded
        // golden case `date-lacks-leading-plus` is the proof.
        assert!(
            e.message.starts_with(
                "the argument ‘y’ lacks a leading '+';\nwhen using an option to specify \
                 date(s), any non-option\nargument must be a format string beginning with '+'"
            ),
            "{e}"
        );
    }

    /// The clock-setting forms carry the card's §5 row 4.
    #[test]
    fn the_clock_forms_are_kept_as_arguments() {
        assert_eq!(
            p(&["-s", "2020-01-01"]),
            DateArgs::SetClock(Box::new(SetClock {
                string: "2020-01-01".into(),
                posix_operand: false,
                utc: false
            }))
        );
        assert_eq!(
            p(&["01010000"]),
            DateArgs::SetClock(Box::new(SetClock {
                string: "01010000".into(),
                posix_operand: true,
                utc: false
            }))
        );
        // `-u` belongs to the clock-setting form as much as to printing (GNU's second
        // usage line is `date [-u|--utc|--universal] [MMDDhhmm…]`).
        assert!(p(&["-u", "01010000"]).set_utc());
    }

    /// `--help`/`--version` end the walk: what stands before them is still parsed.
    #[test]
    fn help_and_version() {
        assert_eq!(p(&["--help"]), DateArgs::Display(Display::Help));
        assert_eq!(p(&["--h"]), DateArgs::Display(Display::Help));
        assert_eq!(p(&["--vers"]), DateArgs::Display(Display::Version));
        assert_eq!(p(&["-d", "x", "--help"]), DateArgs::Display(Display::Help));
        // …but an option error before them is reported first, as GNU's loop does.
        let e = err(&["-Ix", "--help"]);
        assert!(e.message.contains("invalid argument ‘x’"), "{e}");
        // The rows the card §2 lists, in GNU's own wording, plus §3's refused options.
        let h = help_text();
        for row in [
            "Usage: date [OPTION]... [+FORMAT]",
            "  or:  date [-u|--utc|--universal] [MMDDhhmm[[CC]YY][.ss]]",
            "  -d, --date=STRING",
            "  -f, --file=DATEFILE",
            "  -I[FMT], --iso-8601[=FMT]",
            "  -R, --rfc-email",
            "      --rfc-3339=FMT",
            "  -r, --reference=FILE",
            "  -s, --set=STRING",
            "  -u, --utc, --universal",
            "      --debug",
            // 9.4's own help indents this row with two spaces, not six; kept as recorded.
            "  --resolution",
        ] {
            assert!(h.contains(row), "--help must contain {row:?}");
        }
        assert!(version_text().starts_with("date (gvnix, GNU coreutils compatible) 9.4\n"));
    }

    /// `--debug` and `--resolution` are refused (spec card §3, CONTRACT_REQUEST.md §2).
    #[test]
    fn refused_options() {
        for (args, opt) in [
            (vec!["--debug"], "--debug"),
            (vec!["--resolution"], "--resolution"),
        ] {
            let e = err(&args);
            assert_eq!(
                e.message,
                format!("option '{opt}' is not supported by gvnix yet")
            );
        }
        // `-s` is refused by `run()`, not here, so that the card's §5 row 4 is real.
        assert!(p(&["-s", "x"]).is_set());
    }

    /// GNU rewrites `%-N` to `%9N` before formatting (date.c:315-322), and only that:
    /// `date -u +%_-N -d @1.5` prints `5` …, while `%-N` prints `500000000`. Measured
    /// with `cargo xtask gnu-run date -- -u +%N -d @1.5`.
    #[test]
    fn the_resolution_rewrite_is_gnus() {
        let r = |s: &str| String::from_utf8(adjust_resolution(s.as_bytes())).unwrap();
        assert_eq!(r("%-N"), "%9N");
        assert_eq!(r("a%-Nb"), "a%9Nb");
        assert_eq!(r("%_N"), "%_N");
        assert_eq!(r("%-5N"), "%-5N");
        // `%%` is stepped over, so a `-N` after it is not a conversion: GNU's
        // `date -u +'%%-N' -d @1.5` prints `%-N` (measured).
        assert_eq!(r("%%-N"), "%%-N");
        assert_eq!(r("%%-N%-M"), "%%-N%-M");
        assert_eq!(r("%-N%%-N"), "%9N%%-N");
        assert_eq!(r("%-N%-N"), "%9N%9N");
        assert_eq!(r("%-N"), "%9N");
        // `%9M` is not a resolution rewrite; only `%-N` is.
        assert_eq!(r("%9N"), "%9N");
        assert_eq!(r("%-"), "%-");
        assert_eq!(r(""), "");
        assert_eq!(r("%-NX"), "%9NX");
        assert_eq!(
            print(&["+%-N"]).format,
            Format::Custom(b"%9N".to_vec()),
            "the format a run uses is the rewritten one"
        );
        assert_eq!(print(&["+%_-N"]).format, Format::Custom("%_-N".into()));
        // The bytes of the operand are kept as they are, valid UTF-8 or not.
        assert_eq!(
            print(&["+\u{e0}\u{ff}"]).format,
            Format::Custom("\u{e0}\u{ff}".as_bytes().to_vec())
        );
    }

    impl DateArgs {
        fn is_set(&self) -> bool {
            matches!(self, DateArgs::SetClock(_))
        }
        fn set_utc(&self) -> bool {
            match self {
                DateArgs::SetClock(s) => s.utc,
                other => panic!("{other:?}"),
            }
        }
    }
}
