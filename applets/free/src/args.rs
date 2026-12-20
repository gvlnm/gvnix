use gvnix_applet_api::prelude::*;

/// The usage block procps-ng 4.0.4 prints for `--help` (on stdout, exit 0) and after every
/// usage error (on stderr, exit 1) — `usage()` in `src/free.c`, the same bytes both ways:
/// `USAGE_HEADER`, ` free [options]`, `USAGE_OPTIONS`, the option list, `USAGE_SEPARATOR`,
/// the help and version lines, and `USAGE_MAN_TAIL("free(1)")`.
pub const USAGE_TAIL: &str = "\nUsage:\n free [options]\n\nOptions:\n -b, --bytes         show output in bytes\n     --kilo          show output in kilobytes\n     --mega          show output in megabytes\n     --giga          show output in gigabytes\n     --tera          show output in terabytes\n     --peta          show output in petabytes\n -k, --kibi          show output in kibibytes\n -m, --mebi          show output in mebibytes\n -g, --gibi          show output in gibibytes\n     --tebi          show output in tebibytes\n     --pebi          show output in pebibytes\n -h, --human         show human-readable output\n     --si            use powers of 1000 not 1024\n -l, --lohi          show detailed low and high memory statistics\n -L, --line          show output on a single line\n -t, --total         show total for RAM + swap\n -v, --committed     show committed memory and commit limit\n -s N, --seconds N   repeat printing every N seconds\n -c N, --count N     repeat printing N times, then exit\n -w, --wide          wide output\n\n     --help     display this help and exit\n -V, --version  output version information and exit\n\nFor more details see free(1).\n";

/// The `-V`/`--version` text: the core's (08 §2, api-0.137), in procps-ng's terms
/// (`free from gvnix (procps-ng compatible) 4.0.4`, the version tested against); gvnix's
/// own version is `--gvnix-version`. procps prints `printf(PROCPS_NG_VERSION)` here.
pub fn version_text() -> String {
    gvnix_applet_api::version_text(&<crate::Free as gvnix_applet_api::AppletImpl>::META)
}

/// What the command line asked for instead of a report: `--help` prints the usage on
/// stdout and exits 0, `-V`/`--version` the version line (free.c:356-360). Both leave the
/// option loop on the spot, so nothing after them is read or checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// One parsed command line: procps's own flags (`FREE_HUMANREADABLE`, `FREE_SI`, …) and
/// `struct commandline_arguments` (`exponent`, `repeat_interval`, `repeat_counter`).
#[derive(Clone, Debug, Default)]
pub struct FreeArgs {
    /// `args.exponent`: 0 (default, KiB), 1 (`-b`), 2 (`-k`/`--kilo`), …, 6 (`--peta`).
    pub exponent: u32,
    /// `FREE_SI`: `--si`, and every `--kilo`…`--peta` sets it too.
    pub si: bool,
    /// `FREE_HUMANREADABLE` (`-h`, `--human`).
    pub human: bool,
    /// `FREE_LOHI` (`-l`, `--lohi`).
    pub lohi: bool,
    /// `FREE_LINE` (`-L`, `--line`): one line, and it beats the table flags.
    pub line: bool,
    /// `FREE_TOTAL` (`-t`, `--total`).
    pub total: bool,
    /// `FREE_COMMITTED` (`-v`, `--committed`).
    pub committed: bool,
    /// `FREE_WIDE` (`-w`, `--wide`).
    pub wide: bool,
    /// `FREE_REPEAT` with a positive value: the interval between reports in microseconds
    /// (`args.repeat_interval`, a float: 1000000 * the parsed seconds, checked `< 1` in
    /// that shape). `None` without `-s`: with `-c` alone procps still waits its 1000000 µs
    /// default between reports (measured: `free -c 2` takes about a second).
    pub interval_us: Option<u32>,
    /// `FREE_REPEATCOUNT` + `FREE_REPEAT`: `args.repeat_counter`, procps's `int` (`-c`).
    /// `None` without `-c`.
    pub count: Option<i32>,
    /// `--help` / `-V`: reached inside the loop.
    pub display: Option<Display>,
}

pub fn command() -> clap::Command {
    // `free` parses with its own walk (below), as procps does with its `getopt_long` loop:
    // every word comes through as data (as `ps`'s does), and the messages are procps's.
    clap::Command::new("free")
        .infer_long_args(true)
        .disable_help_flag(true)
        .disable_version_flag(true)
        .arg(
            clap::Arg::new("words")
                .num_args(0..)
                .allow_hyphen_values(true)
                .trailing_var_arg(true)
                .value_parser(value_parser!(OsString)),
        )
}

pub fn parse(_m: &clap::ArgMatches, c: &ParseCtx) -> Result<FreeArgs, UsageError> {
    let words: Vec<&[u8]> = c.args.iter().map(|w| w.as_encoded_bytes()).collect();
    let mut w = Walk {
        a: FreeArgs::default(),
        unit_set: false,
        operands: 0,
        ended: false,
        i: 0,
        words: &words,
    };
    w.run()?;
    // `if (optind != argc) usage(stderr);` — the block on its own, exit 1, no message.
    // A display flag exits inside the getopt loop (free.c:356-360), so it wins.
    if w.operands > 0 && w.a.display.is_none() {
        return Err(UsageError::raw(USAGE_TAIL, 1));
    }
    Ok(w.a)
}

/// procps's option values beyond the optstring (its `enum`: `KILO_OPTION`, …).
const KILO: char = '\u{101}';
const MEGA: char = '\u{102}';
const GIGA: char = '\u{103}';
const TERA: char = '\u{104}';
const PETA: char = '\u{105}';
const TEBI: char = '\u{106}';
const PEBI: char = '\u{107}';
const SI: char = '\u{108}';
const LINE: char = '\u{109}';

/// The walk over the command line, in the order procps reads it: glibc's permutation keeps
/// the options wherever they sit, `--` ends the option reading, an operand (a bare `-` is
/// one for glibc too) is counted, and every error leaves the loop at once (each procps
/// error path `exit`s or `usage()`s on the spot).
struct Walk<'w> {
    a: FreeArgs,
    unit_set: bool,
    operands: usize,
    ended: bool,
    i: usize,
    words: &'w [&'w [u8]],
}

impl Walk<'_> {
    fn run(&mut self) -> Result<(), UsageError> {
        while self.i < self.words.len() {
            let word = self.words[self.i];
            self.i += 1;
            if !self.ended && word == b"--" {
                self.ended = true;
                continue;
            }
            if !self.ended && word.first() == Some(&b'-') && word.len() > 1 {
                if word[1] == b'-' {
                    self.long(word)?;
                } else {
                    self.cluster(word)?;
                }
                if self.a.display.is_some() {
                    break;
                }
                continue;
            }
            self.operands += 1;
        }
        Ok(())
    }

    /// `--name`, `--name=value`: prefix-resolved against the long table, exactly as
    /// glibc's `getopt_long` does, with its messages.
    fn long(&mut self, word: &[u8]) -> Result<(), UsageError> {
        let body = &word[2..];
        let (name, inline) = match body.iter().position(|&b| b == b'=') {
            Some(p) => (&body[..p], Some(&body[p + 1..])),
            None => (body, None),
        };
        // glibc prints the option *as typed*, `=value` and all: `--foo=bar` and the
        // ambiguity of `--s=1` carry the whole word (measured against the reference).
        let shown = String::from_utf8_lossy(body).to_string();
        let mut hits = LONGS.iter().filter(|(n, _)| n.as_bytes().starts_with(name));
        let (long_name, code) = match (hits.next(), hits.next()) {
            (None, _) => return Err(with_usage(format!("unrecognized option '--{shown}'"))),
            (Some(_), Some(_)) => {
                let list = LONGS
                    .iter()
                    .filter(|(n, _)| n.as_bytes().starts_with(name))
                    .map(|(n, _)| format!("'--{n}'"))
                    .collect::<Vec<_>>()
                    .join(" ");
                return Err(with_usage(format!(
                    "option '--{shown}' is ambiguous; possibilities: {list}"
                )));
            }
            (Some((long_name, code)), None) => (*long_name, *code),
        };
        if code == 's' || code == 'c' {
            // glibc reads the value before the option is dispatched; the parsers run there.
            let value = match inline {
                Some(v) => v,
                None => match self.words.get(self.i) {
                    Some(v) => {
                        self.i += 1;
                        *v
                    }
                    None => {
                        return Err(with_usage(format!(
                            "option '--{long_name}' requires an argument"
                        )));
                    }
                },
            };
            self.value(code, value)?;
            return Ok(());
        }
        if inline.is_some() {
            // glibc: `--flag=value` where the option takes no argument.
            return Err(with_usage(format!(
                "option '--{long_name}' doesn't allow an argument"
            )));
        }
        match code {
            'V' => self.a.display = Some(Display::Version),
            'h' if long_name == "help" => self.a.display = Some(Display::Help),
            other => self.flag(other)?,
        }
        Ok(())
    }

    /// A short-option cluster: each letter dispatched as `getopt_long` returns it; `-s5`
    /// takes the rest of the word as its value, `-s 5` the next word.
    fn cluster(&mut self, word: &[u8]) -> Result<(), UsageError> {
        let mut j = 1;
        while j < word.len() {
            let c = char::from(word[j]);
            let code = match short_of(c) {
                Some(code) => code,
                None => return Err(with_usage(format!("invalid option -- '{c}'"))),
            };
            if code == 's' || code == 'c' {
                let value = if j + 1 < word.len() {
                    &word[j + 1..]
                } else {
                    match self.words.get(self.i) {
                        Some(v) => {
                            self.i += 1;
                            *v
                        }
                        None => {
                            return Err(with_usage(format!(
                                "option requires an argument -- '{c}'"
                            )));
                        }
                    }
                };
                return self.value(code, value);
            }
            self.flag(code)?;
            if self.a.display.is_some() {
                return Ok(());
            }
            j += 1;
        }
        Ok(())
    }

    /// A flag with no value: the unit checks (`check_unit_set`), the display flags, and
    /// the output flags of free.c's `switch (c)`.
    fn flag(&mut self, code: char) -> Result<(), UsageError> {
        match code {
            'b' => {
                self.check_unit()?;
                self.a.exponent = 1;
            }
            'k' => {
                self.check_unit()?;
                self.a.exponent = 2;
            }
            'm' => {
                self.check_unit()?;
                self.a.exponent = 3;
            }
            'g' => {
                self.check_unit()?;
                self.a.exponent = 4;
            }
            TEBI => {
                self.check_unit()?;
                self.a.exponent = 5;
            }
            PEBI => {
                self.check_unit()?;
                self.a.exponent = 6;
            }
            KILO => {
                self.check_unit()?;
                self.a.exponent = 2;
                self.a.si = true;
            }
            MEGA => {
                self.check_unit()?;
                self.a.exponent = 3;
                self.a.si = true;
            }
            GIGA => {
                self.check_unit()?;
                self.a.exponent = 4;
                self.a.si = true;
            }
            TERA => {
                self.check_unit()?;
                self.a.exponent = 5;
                self.a.si = true;
            }
            PETA => {
                self.check_unit()?;
                self.a.exponent = 6;
                self.a.si = true;
            }
            'h' => self.a.human = true,
            SI => self.a.si = true,
            'l' => self.a.lohi = true,
            LINE => self.a.line = true,
            't' => self.a.total = true,
            'v' => self.a.committed = true,
            'w' => self.a.wide = true,
            'V' => self.a.display = Some(Display::Version),
            _ => {}
        }
        Ok(())
    }

    /// `check_unit_set` (free.c:168-174): the second unit option of the command line —
    /// an `xerrx`, so no usage block follows it.
    fn check_unit(&mut self) -> Result<(), UsageError> {
        if self.unit_set {
            return Err(UsageError::fatal(
                "Multiple unit options don't make sense.",
                1,
            ));
        }
        self.unit_set = true;
        Ok(())
    }

    /// `-s` / `--seconds` / `-c` / `--count`: the value parsers of free.c's cases.
    fn value(&mut self, code: char, bytes: &[u8]) -> Result<(), UsageError> {
        if code == 's' {
            parse_seconds(&mut self.a, bytes)
        } else {
            parse_count(&mut self.a, bytes)
        }
    }
}

/// procps's `longopts` table, in declaration order — the order the possibilities of an
/// ambiguous prefix are listed in (measured: `--s` → `'--si' '--seconds'`).
const LONGS: &[(&str, char)] = &[
    ("bytes", 'b'),
    ("kilo", KILO),
    ("mega", MEGA),
    ("giga", GIGA),
    ("tera", TERA),
    ("peta", PETA),
    ("kibi", 'k'),
    ("mebi", 'm'),
    ("gibi", 'g'),
    ("tebi", TEBI),
    ("pebi", PEBI),
    ("human", 'h'),
    ("si", SI),
    ("lohi", 'l'),
    ("line", LINE),
    ("total", 't'),
    ("committed", 'v'),
    ("seconds", 's'),
    ("count", 'c'),
    ("wide", 'w'),
    ("help", 'h'),
    ("version", 'V'),
];

/// The code a short letter stands for (getopt's optstring `"bkmghlLtvc:ws:V"`).
fn short_of(c: char) -> Option<char> {
    match c {
        'b' | 'k' | 'm' | 'g' | 'h' | 'l' | 'L' | 't' | 'v' | 'w' | 'V' | 's' | 'c' => {
            Some(if c == 'L' { LINE } else { c })
        }
        _ => None,
    }
}

/// `UsageError::new`: the GNU message, and (via `usage_hint`) the usage block after it.
fn with_usage(message: String) -> UsageError {
    UsageError::new(message)
}

/// `case 's'` (free.c:271-287): `args.repeat_interval = 1000000 * strtod_nol_or_err(...)`,
/// then the `args.repeat_interval < 1` check — in that float shape, so the value below
/// 1 µs is refused. `interval_us` is what `usleep()` would get: the float truncated to an
/// integer number of microseconds.
fn parse_seconds(a: &mut FreeArgs, v: &[u8]) -> Result<(), UsageError> {
    match strtod_nol(v) {
        Err(suffix) => Err(UsageError::fatal(
            format!(
                "seconds argument failed: '{}'{suffix}",
                String::from_utf8_lossy(v)
            ),
            1,
        )),
        Ok(num) => {
            // `1000000 *` in double (the parser returns a double), then the store into
            // the float field, then the `< 1` compare (promoted back to double).
            let us = (1000000.0 * num) as f32;
            if (us as f64) < 1.0 {
                return Err(UsageError::fatal(
                    format!(
                        "seconds argument `{}' is not positive number",
                        String::from_utf8_lossy(v)
                    ),
                    1,
                ));
            }
            a.interval_us = Some((us as u64).min(u32::MAX as u64) as u32);
            Ok(())
        }
    }
}

/// `case 'c'` (free.c:288-297): `strtol_or_err`, the `< 1` check (both reporting the raw
/// string with ERANGE's text), and the store into the `int` field.
fn parse_count(a: &mut FreeArgs, v: &[u8]) -> Result<(), UsageError> {
    let s = String::from_utf8_lossy(v).to_string();
    let shown = s.as_str();
    let bad = || UsageError::fatal(format!("failed to parse count argument: '{shown}'"), 1);
    let bad_range = || {
        UsageError::fatal(
            format!("failed to parse count argument: '{shown}': Numerical result out of range"),
            1,
        )
    };
    if v.is_empty() {
        return Err(bad());
    }
    // strtol's shape: leading space, an optional sign, digits, nothing after. Its errno
    // is 0 unless the digits overflow; the message's suffix follows that.
    let mut i = 0;
    while i < v.len() && is_space(v[i]) {
        i += 1;
    }
    let mut neg = false;
    if i < v.len() && (v[i] == b'-' || v[i] == b'+') {
        neg = v[i] == b'-';
        i += 1;
    }
    let mut digits = false;
    let mut acc: i128 = 0;
    let mut overflow = false;
    while i < v.len() && v[i].is_ascii_digit() {
        digits = true;
        if acc < (1i128 << 63) {
            acc = acc * 10 + (v[i] - b'0') as i128;
        } else {
            overflow = true;
        }
        i += 1;
    }
    if !digits || i != v.len() {
        return Err(bad());
    }
    let signed = if neg { -acc } else { acc };
    if overflow || signed > i64::MAX as i128 || signed < i64::MIN as i128 {
        return Err(bad_range());
    }
    // procps stores the long into an int (no check of its own), then tests `< 1` and
    // reports through ERANGE's text.
    let stored = signed as i32;
    if stored < 1 {
        return Err(bad_range());
    }
    a.count = Some(stored);
    Ok(())
}

fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}

// Derived from procps-ng 4.0.4 local/strutils.c, Copyright (C) the procps-ng authors,
// GPL-2.0-or-later (docs/08 §2: gvnix is GPL-3.0-or-later, so procps-derived code is
// allowed once credited; UPSTREAM.md lists it).
///
/// `strtod_nol_or_err` (procps `local/strutils.c:72-122`), which is not the C library's
/// strtod: it strips leading spaces, takes a sign, integer digits, at most one `.` or `,`
/// separator and fraction digits, and stops there — `1.5x` parses as 1.5, `1e999` fails.
/// The accumulator walks the digits with a shrinking 0.1 multiplier like the C does, so
/// the value agrees bit for bit. `Err` carries the `error(3)` suffix (empty when errno
/// was still 0, which is what `strerror(0)` prints nothing for).
fn strtod_nol(s: &[u8]) -> Result<f64, String> {
    let invalid = || Err(": Invalid argument".to_string());
    let bare = || Err(String::new());
    if s.is_empty() {
        return bare();
    }
    let mut num: f64 = 0.0;
    let mut i = 0;
    while i < s.len() && is_space(s[i]) {
        i += 1;
    }
    let mut neg = false;
    if i < s.len() && s[i] == b'-' {
        neg = true;
        i += 1;
    } else if i < s.len() && s[i] == b'+' {
        i += 1;
    }
    // The C first scans the integer digits so `mult` lands on 1.0 at the decimal point
    // (0.1 × 10^count), then adds each digit while shrinking it (strutils.c:96-103).
    let mut radix = i;
    let mut mult = 0.1;
    while radix < s.len() && s[radix].is_ascii_digit() {
        radix += 1;
        mult *= 10.0;
    }
    while i < s.len() && s[i].is_ascii_digit() {
        num += (s[i] - b'0') as f64 * mult;
        mult /= 10.0;
        i += 1;
    }
    if i == s.len() {
        return Ok(if neg { -num } else { num });
    }
    if s[i] != b'.' && s[i] != b',' {
        return invalid();
    }
    i += 1;
    // The fraction restarts the multiplier at 0.1 (strutils.c:110).
    let mut mult = 0.1;
    while i < s.len() && s[i].is_ascii_digit() {
        num += (s[i] - b'0') as f64 * mult;
        mult /= 10.0;
        i += 1;
    }
    if i == s.len() {
        return Ok(if neg { -num } else { num });
    }
    // A trailing tail after the fraction: the C code falls out of the parse with errno
    // still 0, so the message carries no strerror suffix.
    bare()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(args: &[&str]) -> Result<FreeArgs, UsageError> {
        let m = command().get_matches_from(std::iter::once("free").chain(args.iter().copied()));
        let c = ParseCtx {
            args: args.iter().map(|w| std::ffi::OsString::from(*w)).collect(),
            ..ParseCtx::default()
        };
        parse(&m, &c)
    }

    fn err(args: &[&str]) -> (String, Option<u8>) {
        match words(args) {
            Ok(a) => panic!("{args:?} parsed ok: {a:?}"),
            Err(e) => (e.message, e.code),
        }
    }

    #[test]
    fn the_defaults_are_the_exponents_default() {
        let a = words(&[]).unwrap();
        assert_eq!(a.exponent, 0);
        assert!(!a.si && !a.human && !a.lohi && !a.line && !a.total && !a.committed && !a.wide);
        assert_eq!(a.interval_us, None);
        assert_eq!(a.count, None);
        assert_eq!(a.display, None);
    }

    #[test]
    fn every_short_flag_reaches_its_field() {
        let a = words(&["-b"]).unwrap();
        assert_eq!(a.exponent, 1);
        let a = words(&["-k"]).unwrap();
        assert_eq!(a.exponent, 2);
        let a = words(&["-m"]).unwrap();
        assert_eq!(a.exponent, 3);
        let a = words(&["-g"]).unwrap();
        assert_eq!(a.exponent, 4);
        let a = words(&["-h"]).unwrap();
        assert!(a.human, "-h is --human, not help");
        let a = words(&["-l"]).unwrap();
        assert!(a.lohi);
        let a = words(&["-L"]).unwrap();
        assert!(a.line);
        let a = words(&["-t"]).unwrap();
        assert!(a.total);
        let a = words(&["-v"]).unwrap();
        assert!(a.committed);
        let a = words(&["-w"]).unwrap();
        assert!(a.wide);
        let a = words(&["-V"]).unwrap();
        assert_eq!(a.display, Some(Display::Version));
    }

    #[test]
    fn clusters_and_long_forms_agree() {
        // Two unit options in one cluster: procps refuses the second.
        assert!(words(&["-bkm"]).is_err());
        let a = words(&["-Ltw"]).unwrap();
        assert!(a.line && a.total && a.wide);
        for (flag, want, si) in [
            ("--kilo", 2u32, true),
            ("--mega", 3, true),
            ("--giga", 4, true),
            ("--tera", 5, true),
            ("--peta", 6, true),
            ("--kibi", 2, false),
            ("--mebi", 3, false),
            ("--gibi", 4, false),
            ("--tebi", 5, false),
            ("--pebi", 6, false),
        ] {
            let a = words(&[flag]).unwrap();
            assert_eq!(a.exponent, want, "{flag}");
            assert_eq!(a.si, si, "{flag} si");
        }
        assert!(words(&["--human"]).unwrap().human);
        assert!(words(&["--si"]).unwrap().si);
        assert!(words(&["--lohi"]).unwrap().lohi);
        assert!(words(&["--line"]).unwrap().line);
        assert!(words(&["--total"]).unwrap().total);
        assert!(words(&["--committed"]).unwrap().committed);
        assert!(words(&["--wide"]).unwrap().wide);
        assert_eq!(words(&["--help"]).unwrap().display, Some(Display::Help));
        assert_eq!(
            words(&["--version"]).unwrap().display,
            Some(Display::Version)
        );
    }

    #[test]
    fn the_units_options_refuse_two_units() {
        let (m, code) = err(&["-b", "-m"]);
        assert_eq!(m, "Multiple unit options don't make sense.");
        assert_eq!(code, Some(1));
        let (m, _) = err(&["--kilo", "--mebi"]);
        assert_eq!(m, "Multiple unit options don't make sense.");
        // -k with --si is one unit twice, which procps allows.
        assert!(words(&["--kilo", "--si"]).is_ok());
    }

    #[test]
    fn seconds_and_count_take_their_values_in_every_shape() {
        let a = words(&["-s", "2.5"]).unwrap();
        assert_eq!(a.interval_us, Some(2_500_000));
        let a = words(&["-s2.5"]).unwrap();
        assert_eq!(a.interval_us, Some(2_500_000));
        let a = words(&["--seconds", "0.5"]).unwrap();
        assert_eq!(a.interval_us, Some(500_000));
        let a = words(&["--seconds=0.5"]).unwrap();
        assert_eq!(a.interval_us, Some(500_000));
        let a = words(&["-c", "7"]).unwrap();
        assert_eq!(a.count, Some(7));
        let a = words(&["-c7"]).unwrap();
        assert_eq!(a.count, Some(7));
        let a = words(&["--count", "3"]).unwrap();
        assert_eq!(a.count, Some(3));
        let a = words(&["--count=3"]).unwrap();
        assert_eq!(a.count, Some(3));
        // The C `atol` family accepts leading spaces, a sign and leading zeros.
        assert_eq!(words(&["-c", "+2"]).unwrap().count, Some(2));
        assert_eq!(words(&["-c", "01"]).unwrap().count, Some(1));
        assert_eq!(words(&["-c", " 3"]).unwrap().count, Some(3));
    }

    #[test]
    fn seconds_refusals_carry_procps_s_own_words() {
        let (m, code) = err(&["-s", "0"]);
        assert_eq!(m, "seconds argument `0' is not positive number");
        assert_eq!(code, Some(1));
        let (m, _) = err(&["-s", "-1"]);
        assert_eq!(m, "seconds argument `-1' is not positive number");
        let (m, _) = err(&["-s", "0.0000001"]); // 0.1 µs, under 1
        assert!(m.ends_with("' is not positive number"), "{m}");
        let (m, _) = err(&["-s", "abc"]);
        assert_eq!(m, "seconds argument failed: 'abc': Invalid argument");
        let (m, _) = err(&["-s", "1e999"]);
        assert_eq!(m, "seconds argument failed: '1e999': Invalid argument");
        // A tail after the fraction leaves errno 0: no strerror suffix.
        let (m, _) = err(&["-s", "1.5x"]);
        assert_eq!(m, "seconds argument failed: '1.5x'");
    }

    #[test]
    fn count_refusals_carry_the_error_suffix() {
        let (m, code) = err(&["-c", "0"]);
        assert_eq!(
            m,
            "failed to parse count argument: '0': Numerical result out of range"
        );
        assert_eq!(code, Some(1));
        let (m, _) = err(&["-c", "1.5"]);
        assert_eq!(m, "failed to parse count argument: '1.5'");
        let (m, _) = err(&["-c", "-1"]);
        assert_eq!(
            m,
            "failed to parse count argument: '-1': Numerical result out of range"
        );
        let (m, _) = err(&["-c", "1x"]);
        assert_eq!(m, "failed to parse count argument: '1x'");
        let (m, _) = err(&["-c", "18446744073709551616"]);
        assert_eq!(
            m,
            "failed to parse count argument: '18446744073709551616': Numerical result out of range"
        );
    }

    #[test]
    fn missing_values_are_reported_by_name() {
        let (m, _) = err(&["-s"]);
        assert_eq!(m, "option requires an argument -- 's'");
        let (m, _) = err(&["--seconds"]);
        assert_eq!(m, "option '--seconds' requires an argument");
        let (m, _) = err(&["-c"]);
        assert_eq!(m, "option requires an argument -- 'c'");
    }

    #[test]
    fn unknown_and_ambiguous_options_are_reported_like_getopt() {
        let (m, _) = err(&["-Z"]);
        assert_eq!(m, "invalid option -- 'Z'");
        let (m, _) = err(&["--definitely-invalid"]);
        assert_eq!(m, "unrecognized option '--definitely-invalid'");
        // The message carries the word as typed, `=value` and all (review round 1 #4).
        let (m, _) = err(&["--foo=bar"]);
        assert_eq!(m, "unrecognized option '--foo=bar'");
        let (m, _) = err(&["--s", "1"]);
        assert_eq!(
            m,
            "option '--s' is ambiguous; possibilities: '--si' '--seconds'"
        );
        let (m, _) = err(&["--s=1"]);
        assert_eq!(
            m,
            "option '--s=1' is ambiguous; possibilities: '--si' '--seconds'"
        );
        let (m, _) = err(&["--h=1"]);
        assert_eq!(
            m,
            "option '--h=1' is ambiguous; possibilities: '--human' '--help'"
        );
        let (m, _) = err(&["--c=5"]);
        assert_eq!(
            m,
            "option '--c=5' is ambiguous; possibilities: '--committed' '--count'"
        );
        let (m, _) = err(&["--=x"]);
        assert!(
            m.starts_with("option '--=x' is ambiguous; possibilities: '--bytes'"),
            "{m}"
        );
        assert!(m.ends_with("'--version'"), "{m}");
        // A flag with an inline value glibc refuses.
        let (m, _) = err(&["--wide=1"]);
        assert_eq!(m, "option '--wide' doesn't allow an argument");
        let (m, _) = err(&["--help=1"]);
        assert_eq!(m, "option '--help' doesn't allow an argument");
    }

    #[test]
    fn operands_follow_getopt_s_order() {
        // `-` is procps's dash: still an operand here? No — getopt returns it as a
        // non-option only after `--`; before that it is the operand.
        let e = words(&["extra"]).unwrap_err();
        assert!(e.raw && e.message.starts_with('\n') && e.code == Some(1));
        // A display flag ends the loop first: operands after it are ignored.
        assert_eq!(
            words(&["-V", "extra"]).unwrap().display,
            Some(Display::Version)
        );
        assert_eq!(
            words(&["--help", "extra"]).unwrap().display,
            Some(Display::Help)
        );
        // But the report flags do not: the operand is refused.
        let e = words(&["-h", "extra"]).unwrap_err();
        assert!(e.raw && e.message.starts_with('\n'));
        // `--` ends options; what follows is an operand.
        let e = words(&["--", "x"]).unwrap_err();
        assert!(e.raw && e.message.starts_with('\n'));
    }

    #[test]
    fn the_usage_error_is_raw_and_carries_the_block() {
        let e = words(&["extra"]).unwrap_err();
        assert!(e.raw, "the whole text is the usage block");
        assert!(e.message.starts_with('\n'), "{:?}", &e.message[..20]);
        assert!(
            e.message
                .contains("     --help     display this help and exit")
        );
        assert!(e.message.ends_with("For more details see free(1).\n"));
        assert!(!e.hint, "GNU free never prints the Try line");
    }

    #[test]
    fn two_units_through_mixed_forms_refuse() {
        assert!(words(&["-b", "-m", "-t"]).is_err());
        assert!(words(&["--bytes", "--kilo"]).is_err());
    }

    #[test]
    fn strtod_nol_takes_procps_s_grammar() {
        assert_eq!(strtod_nol(b"2").unwrap(), 2.0);
        assert_eq!(strtod_nol(b"2.5").unwrap(), 2.5);
        assert_eq!(strtod_nol(b"2,5").unwrap(), 2.5, "the comma separator");
        assert_eq!(
            strtod_nol(b"  -1.25").unwrap(),
            -1.25,
            "leading spaces and a sign"
        );
        assert_eq!(strtod_nol(b"+0.5").unwrap(), 0.5);
        // Digits then a tail: the radix branch never saw a point or comma, so the C
        // fails with EINVAL before any parse can finish (strutils.c:106).
        assert_eq!(strtod_nol(b"3x").unwrap_err(), ": Invalid argument");
        assert!(strtod_nol(b"abc").is_err(), "no digits at all");
        assert!(
            strtod_nol(b"1e3").is_err(),
            "exponents are not this grammar"
        );
        assert!(strtod_nol(b"").is_err());
        // `1.x`: a bare separator, then a tail — the parse falls out of the loop with
        // errno 0, so the failure carries no suffix (strutils.c:117).
        assert_eq!(strtod_nol(b"1.x").unwrap_err(), "");
        // `1.`: the point takes the radix branch, the fraction is empty, and the
        // end-of-string test passes — the C returns 1.0 (strutils.c:111-115).
        assert_eq!(strtod_nol(b"1.").unwrap(), 1.0);
    }
}
