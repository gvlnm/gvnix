//! `date -d STRING` parsing (gnulib `parse-datetime.y`), pilot subset.
//!
//! Implemented: ISO 8601 dates and times (`2026-01-02`, `2026-01-02T03:04:05.5Z`,
//! `…+02:00`), `YYYYMMDD` and `HHMM` numbers, times with `am`/`pm`, `@EPOCH[.frac]`, the
//! words `now`, `today`, `yesterday`, `tomorrow`, relative items (`N units [ago|hence]`,
//! `+N units`, `next/last/this/first/third…twelfth unit`, `1.5 sec`), GNU's built-in time zone
//! abbreviations (`UTC`, `GMT`, `EST`, `CEST`, military letters, `… DST`), numeric zone
//! offsets, the local zone's own abbreviations (`EDT` in New York selects daylight time), a
//! `TZ="…"` prefix (`TZ="Asia/Kolkata" 2026-01-02 09:00`), and any combination GNU's grammar
//! accepts (`2026-01-02 + 1 day`). Local times go through glibc's `mktime` in the zone
//! ([`Tz::mktime`]) as GNU's do: a time in a DST gap is an invalid date, and relative days,
//! months and years keep the wall-clock time.
//!
//! Not implemented (→ [`GnuParseError::Unsupported`]): month and weekday names
//! (`Jan 2 2026`, `next monday`), `M/D/Y` dates, parenthesised comments.

use super::GnuParseError;
use super::calendar::{breakdown, days_in_month};
use super::size::is_c_space;
use super::tz::{CivilTime, Tz};

const NS: i64 = 1_000_000_000;

/// A point in time: whole seconds since the epoch plus a non-negative nanosecond part
/// (`-1.5 s` is `{ secs: -2, nanos: 500_000_000 }`, which is what `date +%s.%N` prints).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Timestamp {
    /// Seconds since 1970-01-01 00:00:00 UTC (floor).
    pub secs: i64,
    /// Nanoseconds after `secs`, `0..1_000_000_000`.
    pub nanos: u32,
}

impl Timestamp {
    /// Splits nanoseconds since the epoch.
    pub fn from_nanos(ns: i64) -> Timestamp {
        Timestamp {
            secs: ns.div_euclid(NS),
            nanos: ns.rem_euclid(NS) as u32,
        }
    }

    /// Nanoseconds since the epoch, or `None` outside about 1677..2262.
    pub fn to_nanos(self) -> Option<i64> {
        self.secs
            .checked_mul(NS)
            .and_then(|s| s.checked_add(i64::from(self.nanos)))
    }
}

/// Parses a `date -d` string and returns nanoseconds since the epoch.
///
/// `now_ns` is the current time (from `ctx.now()`), `tz` the zone used for local times that
/// carry no zone of their own and for "today". Errors: [`GnuParseError::Invalid`] where GNU
/// prints `date: invalid date ‘…’`, [`GnuParseError::Overflow`] when the result does not fit
/// in `i64` nanoseconds (use [`parse_gnu_date_ts`] for far dates), and
/// [`GnuParseError::Unsupported`] for valid GNU forms outside the pilot (see the module docs).
pub fn parse_gnu_date(s: &str, now_ns: i64, tz: Tz) -> Result<i64, GnuParseError> {
    parse_gnu_date_ts(s, Timestamp::from_nanos(now_ns), tz)?
        .to_nanos()
        .ok_or(GnuParseError::Overflow)
}

/// Leading white space, then an optional `TZ="…"` prefix (`\\` and `\"` escapes) naming the
/// zone for the rest of the string. A prefix without its closing quote, or with another escape,
/// is left in place (and makes the string invalid), as in GNU.
fn tz_prefix<'a>(s: &'a str, tz: &Tz) -> (Tz, &'a str) {
    let t = s.trim_start_matches(|c: char| c.is_ascii() && is_c_space(c as u8));
    if let Some(rest) = t.strip_prefix("TZ=\"") {
        let b = rest.as_bytes();
        let mut value = Vec::new();
        let mut i = 0;
        while i < b.len() {
            match b[i] {
                b'\\' => match b.get(i + 1) {
                    Some(&c) if c == b'\\' || c == b'"' => {
                        value.push(c);
                        i += 1;
                    }
                    _ => break,
                },
                b'"' => {
                    let after = rest[i + 1..]
                        .trim_start_matches(|c: char| c.is_ascii() && is_c_space(c as u8));
                    return (tz.reload(&value), after);
                }
                c => value.push(c),
            }
            i += 1;
        }
    }
    (*tz, t)
}

/// Like [`parse_gnu_date`] with a [`Timestamp`], so years far from 1970 work
/// (`date -d 0001-01-01`). A `TZ="…"` prefix is [`GnuParseError::Unsupported`] here, as before
/// api-0.92; [`parse_gnu_date_zoned`] reads it.
pub fn parse_gnu_date_ts(s: &str, now: Timestamp, tz: Tz) -> Result<Timestamp, GnuParseError> {
    let t = s.trim_start_matches(|c: char| c.is_ascii() && is_c_space(c as u8));
    if t.starts_with("TZ=\"") {
        return Err(GnuParseError::Unsupported);
    }
    parse_gnu_date_zoned(s, now, tz)
}

/// GNU's `parse_datetime` in full: [`parse_gnu_date_ts`] plus a leading `TZ="…"` that names the
/// zone for the rest of the string (`TZ="Asia/Kolkata" 2026-01-02 09:00`), read with `tz`'s
/// `TZDIR`. Pass the run's zone (`ctx.tz()`), so local times, the local abbreviations and
/// "today" follow its rules.
pub fn parse_gnu_date_zoned(s: &str, now: Timestamp, tz: Tz) -> Result<Timestamp, GnuParseError> {
    let (tz, s) = tz_prefix(s, &tz);
    // As documented, the empty string is read as "0" (midnight today).
    let s = if s.is_empty() { "0" } else { s };
    let local = tz.local_names(now.secs);
    let toks = lex(s, &local)?;
    let mut p = Parser {
        toks,
        pos: 0,
        st: State::default(),
    };
    if let Some(Tok::Char(b'@')) = p.peek() {
        return p.timespec();
    }
    p.items()?;
    p.st.finish(now, &tz)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unit {
    Year,
    Month,
    Day(i64), // multiplier: day = 1, week = 7, fortnight = 14
    Hour,
    Minute,
    Second,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Meridian {
    Am,
    Pm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tok {
    /// Unsigned number and its digit count.
    UNum(i64, usize),
    /// Signed number (a sign was written), its digit count, and whether the sign was `-`
    /// (needed for `-00:30`).
    SNum(i64, usize, bool),
    /// Decimal number: floor seconds and nanoseconds (`-1.5` → `(-2, 500_000_000)`), signed?
    Dec(i64, i64, bool),
    Unit(Unit),
    Meridian(Meridian),
    /// now/today (0), yesterday (-1), tomorrow (1)
    DayShift(i64),
    /// last/this/next/first/third…
    Ordinal(i64),
    /// ago (-1) / hence (1)
    Ago(i64),
    /// zone offset in seconds; `true` for daylight zones (`EDT`), which add one hour
    Zone(i64, bool),
    /// one of the local zone's abbreviations: its `tm_isdst` (`None`: used for both)
    LocalZone(Option<bool>),
    /// the military zone `T`, also the ISO 8601 date/time separator
    T,
    Dst,
    Char(u8),
}

type LocalNames = [(&'static str, Option<bool>)];

fn lex(s: &str, tz: &LocalNames) -> Result<Vec<Tok>, GnuParseError> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    loop {
        while i < b.len() && is_c_space(b[i]) {
            i += 1;
        }
        let Some(&c) = b.get(i) else {
            return Ok(out);
        };
        if c.is_ascii_digit() || c == b'-' || c == b'+' {
            let mut sign = 0i64;
            if c == b'-' || c == b'+' {
                sign = if c == b'-' { -1 } else { 1 };
                i += 1;
                while i < b.len() && is_c_space(b[i]) {
                    i += 1;
                }
                if !b.get(i).is_some_and(u8::is_ascii_digit) {
                    // GNU skips a sign that is not followed by a number.
                    continue;
                }
            }
            let start = i;
            // The signed value itself: after a `-` the digits are subtracted, as GNU's lexer
            // does, so `@-9223372036854775808` (i64::MIN, whose magnitude no i64 holds) reads
            // (touch review 2026-11-28, CONTRACT_REQUEST §1; api-0.94).
            let neg = sign < 0;
            let mut v: i64 = 0;
            while let Some(&d) = b.get(i).filter(|d| d.is_ascii_digit()) {
                let d = i64::from(d - b'0');
                v = v
                    .checked_mul(10)
                    .and_then(|v| {
                        if neg {
                            v.checked_sub(d)
                        } else {
                            v.checked_add(d)
                        }
                    })
                    .ok_or(GnuParseError::Invalid)?;
                i += 1;
            }
            let digits = i - start;
            if matches!(b.get(i), Some(b'.' | b',')) && b.get(i + 1).is_some_and(u8::is_ascii_digit)
            {
                i += 1;
                let mut ns: i64 = 0;
                let mut n = 0;
                while let Some(&d) = b.get(i).filter(|d| d.is_ascii_digit()) {
                    if n < 9 {
                        ns = ns * 10 + i64::from(d - b'0');
                        n += 1;
                    }
                    i += 1;
                }
                while n < 9 {
                    ns *= 10;
                    n += 1;
                }
                let (s, ns) = if neg {
                    if ns != 0 {
                        (v.checked_sub(1).ok_or(GnuParseError::Invalid)?, NS - ns)
                    } else {
                        (v, 0)
                    }
                } else {
                    (v, ns)
                };
                out.push(Tok::Dec(s, ns, sign != 0));
            } else if sign != 0 {
                out.push(Tok::SNum(v, digits, neg));
            } else {
                out.push(Tok::UNum(v, digits));
            }
            continue;
        }
        if c.is_ascii_alphabetic() {
            let start = i;
            while i < b.len() && (b[i].is_ascii_alphabetic() || b[i] == b'.') {
                i += 1;
            }
            // ASCII letters and dots only, so the slice is on char boundaries.
            let word = s.get(start..i).unwrap_or_default().to_ascii_uppercase();
            out.push(lookup_word(&word, tz)?);
            continue;
        }
        if c == b'(' || c == b'/' {
            return Err(GnuParseError::Unsupported);
        }
        if !c.is_ascii() {
            return Err(GnuParseError::Invalid);
        }
        out.push(Tok::Char(c));
        i += 1;
    }
}

const MONTHS: [&str; 12] = [
    "JANUARY",
    "FEBRUARY",
    "MARCH",
    "APRIL",
    "MAY",
    "JUNE",
    "JULY",
    "AUGUST",
    "SEPTEMBER",
    "OCTOBER",
    "NOVEMBER",
    "DECEMBER",
];
const DAYS: [&str; 7] = [
    "SUNDAY",
    "MONDAY",
    "TUESDAY",
    "WEDNESDAY",
    "THURSDAY",
    "FRIDAY",
    "SATURDAY",
];

const HOUR: i64 = 3600;
/// gnulib's `time_zone_table` (fixed offsets; `true` = daylight zone, one hour added).
const ZONES: &[(&str, i64, bool)] = &[
    ("WET", 0, false),
    ("WEST", 0, true),
    ("BST", 0, true),
    ("ART", -3 * HOUR, false),
    ("BRT", -3 * HOUR, false),
    ("BRST", -3 * HOUR, true),
    ("NST", -(3 * HOUR + 1800), false),
    ("NDT", -(3 * HOUR + 1800), true),
    ("AST", -4 * HOUR, false),
    ("ADT", -4 * HOUR, true),
    ("CLT", -4 * HOUR, false),
    ("CLST", -4 * HOUR, true),
    ("EST", -5 * HOUR, false),
    ("EDT", -5 * HOUR, true),
    ("CST", -6 * HOUR, false),
    ("CDT", -6 * HOUR, true),
    ("MST", -7 * HOUR, false),
    ("MDT", -7 * HOUR, true),
    ("PST", -8 * HOUR, false),
    ("PDT", -8 * HOUR, true),
    ("AKST", -9 * HOUR, false),
    ("AKDT", -9 * HOUR, true),
    ("HST", -10 * HOUR, false),
    ("HAST", -10 * HOUR, false),
    ("HADT", -10 * HOUR, true),
    ("SST", -12 * HOUR, false),
    ("WAT", HOUR, false),
    ("CET", HOUR, false),
    ("CEST", HOUR, true),
    ("MET", HOUR, false),
    ("MEZ", HOUR, false),
    ("MEST", HOUR, true),
    ("MESZ", HOUR, true),
    ("EET", 2 * HOUR, false),
    ("EEST", 2 * HOUR, true),
    ("CAT", 2 * HOUR, false),
    ("SAST", 2 * HOUR, false),
    ("EAT", 3 * HOUR, false),
    ("MSK", 3 * HOUR, false),
    ("MSD", 3 * HOUR, true),
    ("IST", 5 * HOUR + 1800, false),
    ("SGT", 8 * HOUR, false),
    ("KST", 9 * HOUR, false),
    ("JST", 9 * HOUR, false),
    ("GST", 10 * HOUR, false),
    ("NZST", 12 * HOUR, false),
    ("NZDT", 12 * HOUR, true),
];

/// gnulib's `lookup_word`, in its order of precedence.
fn lookup_word(word: &str, tz: &LocalNames) -> Result<Tok, GnuParseError> {
    match word {
        "AM" | "A.M." => return Ok(Tok::Meridian(Meridian::Am)),
        "PM" | "P.M." => return Ok(Tok::Meridian(Meridian::Pm)),
        _ => {}
    }
    // Month and weekday names, full or abbreviated to three letters (optionally with '.').
    let abbrev = word.len() == 3 || (word.len() == 4 && word.ends_with('.'));
    let is_name = |n: &str| word == n || (abbrev && n.starts_with(&word[..3]));
    if MONTHS.iter().any(|n| is_name(n))
        || DAYS.iter().any(|n| is_name(n))
        || matches!(word, "SEPT" | "TUES" | "WEDNES" | "THUR" | "THURS")
    {
        return Err(GnuParseError::Unsupported);
    }
    if word == "DST" {
        return Ok(Tok::Dst);
    }
    let unit = |w: &str| match w {
        "YEAR" => Some(Unit::Year),
        "MONTH" => Some(Unit::Month),
        "FORTNIGHT" => Some(Unit::Day(14)),
        "WEEK" => Some(Unit::Day(7)),
        "DAY" => Some(Unit::Day(1)),
        "HOUR" => Some(Unit::Hour),
        "MINUTE" | "MIN" => Some(Unit::Minute),
        "SECOND" | "SEC" => Some(Unit::Second),
        _ => None,
    };
    if let Some(u) = unit(word) {
        return Ok(Tok::Unit(u));
    }
    if word.len() > 1
        && let Some(u) = word.strip_suffix('S').and_then(unit)
    {
        return Ok(Tok::Unit(u));
    }
    let rel = match word {
        "TOMORROW" => Some(Tok::DayShift(1)),
        "YESTERDAY" => Some(Tok::DayShift(-1)),
        "TODAY" | "NOW" => Some(Tok::DayShift(0)),
        "LAST" => Some(Tok::Ordinal(-1)),
        "THIS" => Some(Tok::Ordinal(0)),
        "NEXT" | "FIRST" => Some(Tok::Ordinal(1)),
        "THIRD" => Some(Tok::Ordinal(3)),
        "FOURTH" => Some(Tok::Ordinal(4)),
        "FIFTH" => Some(Tok::Ordinal(5)),
        "SIXTH" => Some(Tok::Ordinal(6)),
        "SEVENTH" => Some(Tok::Ordinal(7)),
        "EIGHTH" => Some(Tok::Ordinal(8)),
        "NINTH" => Some(Tok::Ordinal(9)),
        "TENTH" => Some(Tok::Ordinal(10)),
        "ELEVENTH" => Some(Tok::Ordinal(11)),
        "TWELFTH" => Some(Tok::Ordinal(12)),
        "AGO" => Some(Tok::Ago(-1)),
        "HENCE" => Some(Tok::Ago(1)),
        _ => None,
    };
    if let Some(t) = rel {
        return Ok(t);
    }
    if let Some(t) = lookup_zone(word, tz) {
        return Ok(t);
    }
    if word.len() == 1 {
        let c = word.as_bytes()[0];
        let hours = match c {
            b'A'..=b'I' => i64::from(c - b'A') + 1,
            b'K'..=b'M' => i64::from(c - b'K') + 10,
            b'N'..=b'Y' => -(i64::from(c - b'N') + 1),
            b'Z' => 0,
            // 'J' (the observer's local time) is not in gnulib's table.
            _ => return Err(GnuParseError::Unsupported),
        };
        if c == b'T' {
            return Ok(Tok::T);
        }
        return Ok(Tok::Zone(hours * HOUR, false));
    }
    let stripped: String = word.chars().filter(|&c| c != '.').collect();
    if stripped.len() != word.len()
        && let Some(t) = lookup_zone(&stripped, tz)
    {
        return Ok(t);
    }
    Err(GnuParseError::Invalid)
}

/// gnulib's `lookup_zone`: UTC's names, then the local zone's abbreviations (compared with the
/// upper-cased word, so only upper-case ones can match), then the built-in table.
fn lookup_zone(word: &str, local: &LocalNames) -> Option<Tok> {
    if matches!(word, "GMT" | "UT" | "UTC") {
        return Some(Tok::Zone(0, false));
    }
    if let Some(&(_, isdst)) = local.iter().find(|(n, _)| !n.is_empty() && *n == word) {
        return Some(Tok::LocalZone(isdst));
    }
    ZONES
        .iter()
        .find(|z| z.0 == word)
        .map(|&(_, off, dst)| Tok::Zone(off, dst))
}

#[derive(Default)]
struct Rel {
    year: i64,
    month: i64,
    day: i64,
    hour: i64,
    minute: i64,
    second: i64,
    ns: i64,
}

#[derive(Default)]
struct State {
    dates_seen: u32,
    times_seen: u32,
    zones_seen: u32,
    local_zones_seen: u32,
    dsts_seen: u32,
    /// `tm_isdst` from a local zone abbreviation (`None` = -1).
    local_isdst: Option<bool>,
    rels_seen: bool,
    year: i64,
    year_digits: usize,
    month: i64,
    day: i64,
    hour: i64,
    minute: i64,
    second: i64,
    ns: i64,
    meridian: Option<Meridian>,
    zone: i64,
    rel: Rel,
}

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
    st: State,
}

fn add(a: i64, b: i64) -> Result<i64, GnuParseError> {
    a.checked_add(b).ok_or(GnuParseError::Overflow)
}

fn mul(a: i64, b: i64) -> Result<i64, GnuParseError> {
    a.checked_mul(b).ok_or(GnuParseError::Overflow)
}

/// gnulib `time_zone_hhmm`: `+5` = 5 hours, `+0530` = 5:30, `+5:30`; result in seconds.
fn zone_hhmm(
    value: i64,
    digits: usize,
    negative: bool,
    minutes: Option<i64>,
) -> Result<i64, GnuParseError> {
    let total_min = match minutes {
        None if digits <= 2 => value * 60,
        None => value / 100 * 60 + value % 100,
        Some(_) if digits > 2 => return Err(GnuParseError::Invalid),
        Some(mm) => value * 60 + if negative { -mm } else { mm },
    };
    if total_min.abs() > 24 * 60 {
        return Err(GnuParseError::Invalid);
    }
    Ok(total_min * 60)
}

impl Parser {
    fn peek(&self) -> Option<Tok> {
        self.toks.get(self.pos).copied()
    }

    fn peek_at(&self, k: usize) -> Option<Tok> {
        self.toks.get(self.pos + k).copied()
    }

    fn next(&mut self) -> Option<Tok> {
        let t = self.peek();
        self.pos += 1;
        t
    }

    /// `@N[.frac]` — the whole string.
    fn timespec(&mut self) -> Result<Timestamp, GnuParseError> {
        self.pos += 1;
        let ts = match self.next() {
            Some(Tok::UNum(v, _) | Tok::SNum(v, _, _)) => Timestamp { secs: v, nanos: 0 },
            Some(Tok::Dec(s, ns, _)) => Timestamp {
                secs: s,
                nanos: ns as u32,
            },
            _ => return Err(GnuParseError::Invalid),
        };
        if self.peek().is_some() {
            return Err(GnuParseError::Invalid);
        }
        Ok(ts)
    }

    fn items(&mut self) -> Result<(), GnuParseError> {
        while let Some(t) = self.peek() {
            match t {
                Tok::UNum(v, digits) => {
                    if self.peek_at(1) == Some(Tok::Char(b':')) {
                        self.time(true)?;
                    } else if let Some(Tok::Meridian(m)) = self.peek_at(1) {
                        self.pos += 2;
                        self.set_time(v, 0, 0, 0, Some(m));
                    } else if let (Some(Tok::SNum(mo, _, _)), Some(Tok::SNum(d, _, _))) =
                        (self.peek_at(1), self.peek_at(2))
                        && mo < 0
                        && d < 0
                    {
                        self.pos += 3;
                        self.st.dates_seen += 1;
                        self.st.year = v;
                        self.st.year_digits = digits;
                        self.st.month = -mo;
                        self.st.day = -d;
                        if self.peek() == Some(Tok::T) {
                            // ISO 8601 "dateTtime": the T must be followed by a time.
                            self.pos += 1;
                            match (self.peek(), self.peek_at(1)) {
                                (Some(Tok::UNum(..)), Some(Tok::Char(b':'))) => self.time(false)?,
                                _ => return Err(GnuParseError::Invalid),
                            }
                        }
                    } else if let Some(Tok::Unit(u)) = self.peek_at(1) {
                        self.pos += 2;
                        self.relunit(v, 0, u)?;
                    } else {
                        self.pos += 1;
                        self.number(v, digits);
                    }
                }
                Tok::SNum(v, _, _) => match self.peek_at(1) {
                    Some(Tok::Unit(u)) => {
                        self.pos += 2;
                        self.relunit(v, 0, u)?;
                    }
                    _ => return Err(GnuParseError::Invalid),
                },
                Tok::Dec(s, ns, _) => match self.peek_at(1) {
                    Some(Tok::Unit(Unit::Second)) => {
                        self.pos += 2;
                        self.relunit(s, ns, Unit::Second)?;
                    }
                    _ => return Err(GnuParseError::Invalid),
                },
                Tok::Ordinal(n) => match self.peek_at(1) {
                    Some(Tok::Unit(u)) => {
                        self.pos += 2;
                        self.relunit(n, 0, u)?;
                    }
                    _ => return Err(GnuParseError::Invalid),
                },
                Tok::Unit(u) => {
                    self.pos += 1;
                    self.relunit(1, 0, u)?;
                }
                Tok::DayShift(n) => {
                    self.pos += 1;
                    self.st.rels_seen = true;
                    self.st.rel.day = add(self.st.rel.day, n)?;
                }
                Tok::Zone(off, dst) => {
                    self.pos += 1;
                    self.zone(off, dst)?;
                }
                Tok::T => {
                    self.pos += 1;
                    self.zone(-7 * HOUR, false)?;
                }
                Tok::LocalZone(isdst) => {
                    self.pos += 1;
                    self.st.local_zones_seen += 1;
                    self.st.local_isdst = isdst;
                    if self.peek() == Some(Tok::Dst) {
                        self.pos += 1;
                        self.st.local_isdst = Some(true);
                        self.st.dsts_seen += 1;
                    }
                }
                Tok::Meridian(_) | Tok::Ago(_) | Tok::Dst | Tok::Char(_) => {
                    return Err(GnuParseError::Invalid);
                }
            }
        }
        Ok(())
    }

    /// `H:M[:S[.frac]] [am|pm | ±zone]`
    fn time(&mut self, allow_meridian: bool) -> Result<(), GnuParseError> {
        let Some(Tok::UNum(h, _)) = self.next() else {
            return Err(GnuParseError::Invalid);
        };
        self.pos += 1; // ':'
        let Some(Tok::UNum(m, _)) = self.next() else {
            return Err(GnuParseError::Invalid);
        };
        let (mut s, mut ns) = (0, 0);
        if self.peek() == Some(Tok::Char(b':')) {
            self.pos += 1;
            match self.next() {
                Some(Tok::UNum(v, _)) => s = v,
                Some(Tok::Dec(v, n, false)) => (s, ns) = (v, n),
                _ => return Err(GnuParseError::Invalid),
            }
        }
        let mut meridian = None;
        match self.peek() {
            Some(Tok::Meridian(mer)) if allow_meridian => {
                self.pos += 1;
                meridian = Some(mer);
            }
            Some(Tok::SNum(v, digits, neg)) => {
                self.pos += 1;
                let minutes = self.colon_minutes()?;
                self.st.zones_seen += 1;
                self.st.zone = zone_hhmm(v, digits, neg, minutes)?;
            }
            _ => {}
        }
        self.set_time(h, m, s, ns, meridian);
        Ok(())
    }

    fn colon_minutes(&mut self) -> Result<Option<i64>, GnuParseError> {
        if self.peek() == Some(Tok::Char(b':')) {
            self.pos += 1;
            match self.next() {
                Some(Tok::UNum(mm, _)) => Ok(Some(mm)),
                _ => Err(GnuParseError::Invalid),
            }
        } else {
            Ok(None)
        }
    }

    fn set_time(&mut self, h: i64, m: i64, s: i64, ns: i64, meridian: Option<Meridian>) {
        let st = &mut self.st;
        st.times_seen += 1;
        st.hour = h;
        st.minute = m;
        st.second = s;
        st.ns = ns;
        st.meridian = meridian;
    }

    /// A time zone word, optionally followed by `DST`, a numeric offset, or a relative item.
    fn zone(&mut self, off: i64, dst: bool) -> Result<(), GnuParseError> {
        self.st.zones_seen += 1;
        let mut off = off + if dst { HOUR } else { 0 };
        match self.peek() {
            Some(Tok::Dst) if !dst => {
                self.pos += 1;
                off += HOUR;
            }
            Some(Tok::SNum(v, digits, neg)) if !matches!(self.peek_at(1), Some(Tok::Unit(_))) => {
                self.pos += 1;
                let minutes = self.colon_minutes()?;
                off += zone_hhmm(v, digits, neg, minutes)?;
            }
            _ => {}
        }
        self.st.zone = off;
        Ok(())
    }

    /// `N unit [ago|hence]`
    fn relunit(&mut self, n: i64, ns: i64, unit: Unit) -> Result<(), GnuParseError> {
        let factor = match self.peek() {
            Some(Tok::Ago(f)) => {
                self.pos += 1;
                f
            }
            _ => 1,
        };
        let n = mul(n, factor)?;
        let r = &mut self.st.rel;
        match unit {
            Unit::Year => r.year = add(r.year, n)?,
            Unit::Month => r.month = add(r.month, n)?,
            Unit::Day(k) => r.day = add(r.day, mul(n, k)?)?,
            Unit::Hour => r.hour = add(r.hour, n)?,
            Unit::Minute => r.minute = add(r.minute, n)?,
            Unit::Second => {
                r.second = add(r.second, n)?;
                r.ns = add(r.ns, ns * factor)?;
            }
        }
        self.st.rels_seen = true;
        Ok(())
    }

    /// gnulib's `number` rule for a bare unsigned number.
    fn number(&mut self, v: i64, digits: usize) {
        let st = &mut self.st;
        if st.dates_seen > 0
            && st.year_digits == 0
            && !st.rels_seen
            && (st.times_seen > 0 || digits > 2)
        {
            st.year = v;
            st.year_digits = digits;
        } else if digits > 4 {
            st.dates_seen += 1;
            st.day = v % 100;
            st.month = v / 100 % 100;
            st.year = v / 10000;
            st.year_digits = digits - 4;
        } else {
            st.times_seen += 1;
            if digits <= 2 {
                st.hour = v;
                st.minute = 0;
            } else {
                st.hour = v / 100;
                st.minute = v % 100;
            }
            st.second = 0;
            st.ns = 0;
            st.meridian = None;
        }
    }
}

impl State {
    /// gnulib's `parse_datetime_body` after the parse: `mktime` of the local date and time in
    /// `tz` (checked: a time that does not occur is invalid; with a zone given, retried in that
    /// fixed zone), relative years, months and days by a second `mktime`, the zone applied, then
    /// relative hours, minutes and seconds added to the instant.
    fn finish(self, now: Timestamp, tz: &Tz) -> Result<Timestamp, GnuParseError> {
        if self.dates_seen > 1
            || self.times_seen > 1
            || self.dsts_seen > 1
            || self.zones_seen + self.local_zones_seen > 1
        {
            return Err(GnuParseError::Invalid);
        }
        let n = breakdown(now.secs, now.nanos, tz);
        let (mut year, month, day) = if self.dates_seen > 0 {
            (self.year, self.month, self.day)
        } else {
            (n.year, i64::from(n.mon), i64::from(n.mday))
        };
        if self.dates_seen > 0 && self.year_digits == 2 {
            year += if year < 69 { 2000 } else { 1900 };
        }
        let (hour, minute, second, ns) = if self.times_seen > 0 {
            let hour = match self.meridian {
                None if (0..24).contains(&self.hour) => self.hour,
                Some(m) if (1..=12).contains(&self.hour) => {
                    self.hour % 12 + if m == Meridian::Pm { 12 } else { 0 }
                }
                _ => return Err(GnuParseError::Invalid),
            };
            (hour, self.minute, self.second, self.ns)
        } else if self.rels_seen && self.dates_seen == 0 {
            (
                i64::from(n.hour),
                i64::from(n.min),
                i64::from(n.sec),
                i64::from(n.nsec),
            )
        } else {
            (0, 0, 0, 0)
        };
        if !(1..=12).contains(&month)
            || day < 1
            || day > i64::from(days_in_month(year, month as u32))
            || !(0..60).contains(&minute)
            || !(0..60).contains(&second)
        {
            return Err(GnuParseError::Invalid);
        }
        // tm_isdst: now's for a purely relative string, -1 once a date or time is given, or what
        // a local zone abbreviation says.
        let isdst = if self.local_zones_seen > 0 {
            self.local_isdst
        } else if self.dates_seen > 0 || self.times_seen > 0 {
            None
        } else {
            Some(tz.is_dst_at(now.secs))
        };
        let base = CivilTime {
            year,
            month,
            day,
            hour,
            minute,
            second,
        };
        let (mut start, mut utcoff) = match tz.local_to_utc(base, isdst) {
            Some(t) => (t, tz.offset_at(t)),
            None if self.zones_seen > 0 => {
                let fixed =
                    Tz::fixed(i32::try_from(self.zone).map_err(|_| GnuParseError::Invalid)?);
                let t = fixed
                    .local_to_utc(base, isdst)
                    .ok_or(GnuParseError::Overflow)?;
                (t, fixed.offset_at(t))
            }
            None => return Err(overflow_or_invalid(base)),
        };
        let r = &self.rel;
        if r.year != 0 || r.month != 0 || r.day != 0 {
            let moved = CivilTime {
                year: add(year, r.year)?,
                month: add(month, r.month)?,
                day: add(day, r.day)?,
                ..base
            };
            start = tz.mktime(moved, isdst).ok_or(GnuParseError::Overflow)?;
            utcoff = tz.offset_at(start);
        }
        let wide = |v: i64| i128::from(v);
        let mut secs = wide(start);
        if self.zones_seen > 0 {
            secs -= wide(self.zone) - i128::from(utcoff);
        }
        let total_ns: i128 = (secs + wide(r.hour) * 3600 + wide(r.minute) * 60 + wide(r.second))
            * i128::from(NS)
            + wide(ns)
            + wide(r.ns);
        let secs = total_ns.div_euclid(i128::from(NS));
        let nanos = total_ns.rem_euclid(i128::from(NS)) as u32;
        let secs = i64::try_from(secs).map_err(|_| GnuParseError::Overflow)?;
        Ok(Timestamp { secs, nanos })
    }
}

/// A local time `mktime` could not place: out of `i64` range (overflow), or one that does not
/// occur in the zone (invalid).
fn overflow_or_invalid(t: CivilTime) -> GnuParseError {
    let fits = Tz::utc().local_to_utc(t, None).is_some();
    if fits {
        GnuParseError::Invalid
    } else {
        GnuParseError::Overflow
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "now" used by the relative tests: 2026-11-06 13:32:52.12 UTC (a Friday).
    const NOW: Timestamp = Timestamp {
        secs: 1_793_971_972,
        nanos: 120_000_000,
    };
    const DAY: i64 = 86_400;
    /// 2026-11-06 00:00:00 UTC
    const MIDNIGHT: i64 = 1_793_923_200;

    fn d(s: &str) -> Result<Timestamp, GnuParseError> {
        parse_gnu_date_ts(s, NOW, Tz::utc())
    }

    fn secs(s: &str) -> i64 {
        match d(s) {
            Ok(t) => t.secs,
            Err(e) => panic!("{s:?}: {e}"),
        }
    }

    fn at(secs: i64, nanos: u32) -> Result<Timestamp, GnuParseError> {
        Ok(Timestamp { secs, nanos })
    }

    // `TZ=UTC date -d STRING +%s.%N` (GNU 9.4)
    #[test]
    fn absolute_forms() {
        let cases: &[(&str, i64, u32)] = &[
            ("2026-01-02", 1_767_312_000, 0),
            ("  2026-01-02  ", 1_767_312_000, 0),
            ("2026-1-2", 1_767_312_000, 0),
            ("26-01-02", 1_767_312_000, 0),
            ("69-01-02", -31_449_600, 0),
            ("68-01-02", 3_092_688_000, 0),
            ("1-01-02", -62_135_510_400, 0),
            ("100-01-02", -59_011_372_800, 0),
            ("12026-01-02", 317_336_832_000, 0),
            ("0001-01-01", -62_135_596_800, 0),
            ("9999-12-31", 253_402_214_400, 0),
            ("1969-12-31 23:59:59", -1, 0),
            ("20260102", 1_767_312_000, 0),
            ("202601021", 577_202_025_600, 0),
            ("2026-01-02 03:04:05", 1_767_323_045, 0),
            ("2026-01-02  03:04:05", 1_767_323_045, 0),
            ("2026-01-02 3:4:5", 1_767_323_045, 0),
            ("2026-1-2 3:4", 1_767_323_040, 0),
            ("2026-01-02 03:04", 1_767_323_040, 0),
            ("2026-01-02T03:04", 1_767_323_040, 0),
            ("2026-01-02T03:04:05", 1_767_323_045, 0),
            ("2026-01-02 T03:04:05", 1_767_323_045, 0),
            ("2026-01-02T 03:04:05", 1_767_323_045, 0),
            ("2026-01-02T03:04:05Z", 1_767_323_045, 0),
            ("2026-01-02t03:04:05z", 1_767_323_045, 0),
            ("2026-01-02 03:04:05Z", 1_767_323_045, 0),
            ("2026-01-02 03:04:05 Z", 1_767_323_045, 0),
            ("2026-01-02 03:04:05 UTC", 1_767_323_045, 0),
            ("2026-01-02 03:04:05 utc", 1_767_323_045, 0),
            ("2026-01-02 03:04:05 GMT", 1_767_323_045, 0),
            ("2026-01-02 03:04:05 UT", 1_767_323_045, 0),
            ("2026-01-02 UTC", 1_767_312_000, 0),
            (
                "2026-01-02 03:04:05.123456789123",
                1_767_323_045,
                123_456_789,
            ),
            ("2026-01-02 03:04:05.000000000999", 1_767_323_045, 0),
            ("2026-01-02T03:04:05,5", 1_767_323_045, 500_000_000),
            ("2026-01-02 03:04:05,123", 1_767_323_045, 123_000_000),
            ("2026-01-02T03:04:05.5Z", 1_767_323_045, 500_000_000),
            ("2026-01-02 0304", 1_767_323_040, 0),
            ("20260102 03:04", 1_767_323_040, 0),
            ("2026-01-02 3", 1_767_322_800, 0),
            ("2026-01-02 345", 1_767_325_500, 0),
            ("2026-01-02 3pm", 1_767_366_000, 0),
            ("2026-01-02 3:04:05 pm", 1_767_366_245, 0),
            ("2026-01-02 03:04:05pm", 1_767_366_245, 0),
        ];
        for &(s, sec, ns) in cases {
            assert_eq!(d(s), at(sec, ns), "{s:?}");
        }
    }

    // Zone offsets and names (`TZ=UTC date -d STRING +%s`).
    #[test]
    fn zones() {
        let b = "2026-01-02 03:04:05";
        let cases: &[(&str, i64)] = &[
            ("2026-01-02T03:04:05+02:00", 1_767_315_845),
            ("2026-01-02T03:04:05 +02:00", 1_767_315_845),
            ("2026-01-02T03:04:05+2:00", 1_767_315_845),
            ("2026-01-02T03:04:05+02", 1_767_315_845),
            ("2026-01-02T03:04:05-0130", 1_767_328_445),
            ("2026-01-02 03:04:05 +0200", 1_767_315_845),
            ("2026-01-02 03:04:05 -02", 1_767_330_245),
            ("2026-01-02 03:04:05+0530", 1_767_303_245),
            ("2026-01-02 03:04:05 +530", 1_767_303_245),
            ("2026-01-02 03:04:05 +14:00", 1_767_272_645),
            ("2026-01-02 03:04:05 -00:30", 1_767_324_845),
            ("2026-01-02 03:04:05 +1:75", 1_767_314_945),
            ("2026-01-02 03:04:05 -0", 1_767_323_045),
            // A signed number right after a time is a zone, even before a unit word:
            // 03:04:05+01 and then "hour" = +1 hour.
            ("2026-01-02 03:04:05 +1 hour", 1_767_323_045),
            ("2026-01-02 03:04:05 + 1 hour", 1_767_323_045),
            ("2026-01-02 03:04 +1 hour", 1_767_323_040),
            ("2026-01-02 03:04 +1", 1_767_319_440),
            ("2026-01-02 03:04:05 UTC+5", 1_767_305_045),
            ("2026-01-02 03:04:05 UTC +5", 1_767_305_045),
            ("2026-01-02 03:04:05 Z+5", 1_767_305_045),
            ("2026-01-02 03:04:05 UTC-0530", 1_767_342_845),
            // ...but after a zone name, "+5 hours" is relative.
            ("2026-01-02 03:04:05 UTC+5 hours", 1_767_341_045),
            ("2026-01-02T03:04:05Z + 1 hour", 1_767_326_645),
            ("2026-01-02T03:04:05Z +1 hour", 1_767_326_645),
            ("2026-01-02 03:04:05 +02:00 +1 hour", 1_767_319_445),
            ("2026-01-02 03:04:05 +02 1 day", 1_767_402_245),
            ("2026-01-02T03:04:05+02:00 2 days ago", 1_767_143_045),
        ];
        for &(s, want) in cases {
            assert_eq!(secs(s), want, "{s:?}");
        }
        let named: &[(&str, i64)] = &[
            ("T", 1_767_348_245),
            ("A", 1_767_319_445),
            ("N", 1_767_326_645),
            ("M", 1_767_279_845),
            ("Y", 1_767_366_245),
            ("EST", 1_767_341_045),
            ("est", 1_767_341_045),
            ("E.S.T.", 1_767_341_045),
            ("EDT", 1_767_337_445),
            ("EST DST", 1_767_337_445),
            ("UTC DST", 1_767_319_445),
            ("CET", 1_767_319_445),
            ("IST", 1_767_303_245),
            ("NST", 1_767_335_645),
            ("NZDT", 1_767_276_245),
            ("HAST", 1_767_359_045),
            ("MEZ", 1_767_319_445),
            ("BST", 1_767_319_445),
        ];
        for &(z, want) in named {
            assert_eq!(secs(&format!("{b} {z}")), want, "{z:?}");
        }
    }

    // The local zone's own abbreviation is a zone word too, and local times use `tz`.
    #[test]
    fn local_zone() {
        let ist = Tz::parse("IST-5:30").unwrap_or_else(|| panic!("tz"));
        let kolkata = |s: &str| parse_gnu_date_ts(s, NOW, ist).map(|t| t.secs);
        // `TZ=UTC-5:30 date -d 2026-01-02 +%s`
        assert_eq!(kolkata("2026-01-02"), Ok(1_767_292_200));
        assert_eq!(kolkata("2026-01-02 03:04:05Z"), Ok(1_767_323_045));
        assert_eq!(kolkata("2026-01-02 03:04:05 IST"), Ok(1_767_303_245));
        let foo = Tz::parse("FOO3").unwrap_or_else(|| panic!("tz"));
        assert_eq!(
            parse_gnu_date_ts("2026-01-02 FOO", NOW, foo).map(|t| t.secs),
            Ok(1_767_312_000 + 3 * 3600)
        );
        // `TZ=UTC-5:30 date -d '' +%s` on 2026-11-06 → midnight in +05:30
        assert_eq!(
            parse_gnu_date_ts("", NOW, ist).map(|t| t.secs),
            Ok(MIDNIGHT - 19_800)
        );
    }

    #[test]
    fn epoch() {
        assert_eq!(d("@0"), at(0, 0));
        assert_eq!(d("@1.5"), at(1, 500_000_000));
        assert_eq!(d("@-1.5"), at(-2, 500_000_000)); // date +%s.%N → -2.500000000
        assert_eq!(d("@-0.000000001"), at(-1, 999_999_999));
        assert_eq!(d("@0.9999999999"), at(0, 999_999_999)); // truncated, not rounded
        assert_eq!(d("@ 5"), at(5, 0));
        assert_eq!(d("@+5"), at(5, 0));
        assert_eq!(d("@  -1.5"), at(-2, 500_000_000));
        assert_eq!(d("@- 1"), at(-1, 0));
        assert_eq!(d("@-0"), at(0, 0));
        assert_eq!(d("@1767323045,5"), at(1_767_323_045, 500_000_000));
        // the extremes of time_t: i64::MIN reads too, though its magnitude is no i64
        // (touch review 2026-11-28; GNU touch -d @-9223372036854775808 exits 0)
        assert_eq!(d("@9223372036854775807"), at(i64::MAX, 0));
        assert_eq!(d("@-9223372036854775808"), at(i64::MIN, 0));
        assert_eq!(d("@-9223372036854775809"), Err(GnuParseError::Invalid));
        assert_eq!(d("@9223372036854775808"), Err(GnuParseError::Invalid));
        // below i64::MIN by a fraction: no instant
        assert_eq!(d("@-9223372036854775808.5"), Err(GnuParseError::Invalid));
        for bad in ["@", "@1e3", "@5 1 day", "@x", "@1.", "1 @5"] {
            assert_eq!(d(bad), Err(GnuParseError::Invalid), "{bad:?}");
        }
    }

    #[test]
    fn relative_to_now() {
        let now = NOW.secs;
        let cases: &[(&str, i64)] = &[
            ("now", now),
            ("NOW", now),
            ("today", now),
            ("Today", now),
            ("yesterday", now - DAY),
            ("tomorrow", now + DAY),
            ("1 day ago", now - DAY),
            ("2 days", now + 2 * DAY),
            ("+3 hours", now + 3 * 3600),
            ("-3 hours", now - 3 * 3600),
            ("3 hours ago", now - 3 * 3600),
            ("1 sec", now + 1),
            ("2 secs", now + 2),
            ("1 secs ago", now - 1),
            ("12 seconds", now + 12),
            ("2 min", now + 120),
            ("2 mins", now + 120),
            ("1 minutes ago", now - 60),
            ("1 week", now + 7 * DAY),
            ("1 weeks", now + 7 * DAY),
            ("1 fortnight", now + 14 * DAY),
            ("2 fortnights", now + 28 * DAY),
            ("1 DAY", now + DAY),
            ("1day", now + DAY),
            ("+1day", now + DAY),
            ("day", now + DAY),
            ("days", now + DAY),
            ("1 days days", now + 2 * DAY),
            ("next day", now + DAY),
            ("last day", now - DAY),
            ("this day", now),
            ("this hour", now),
            ("next hour", now + 3600),
            ("first day", now + DAY),
            ("third week", now + 21 * DAY),
            ("twelfth hour", now + 12 * 3600),
            ("second hour", now + 3601), // "second" is the unit, not an ordinal
            ("-1 day ago", now + DAY),
            ("-1 days ago", now + DAY),
            ("1 day hence", now + DAY),
            ("1 day 2 hours", now + DAY + 7200),
            ("1 day 2 hours ago", now + DAY - 7200), // ago negates one item
            ("2 hours ago 1 day", now + DAY - 7200),
            ("1 hour 1 hour ago", now),
            ("1 hour ago 2 days", now + 2 * DAY - 3600),
            ("yesterday 1 hour ago", now - DAY - 3600),
            ("yesterday tomorrow", now),
            ("now now", now),
            ("now 1 day", now + DAY),
            ("today 1 day", now + DAY),
            ("0 days", now),
            ("+ 1 day", now + DAY),
            ("- 1 day", now - DAY),
            ("+-1 day", now - DAY), // a sign without digits is skipped
            ("--1 day", now - DAY),
            ("1 - day", now + DAY),
            ("1 sec next day", now + 1 + DAY),
            // 2026-11-06 + 1 month = 2026-12-06; + 1 year = 2027-11-06
            ("1 month", now + 30 * DAY),
            ("1 year", now + 365 * DAY),
            ("12 months", now + 365 * DAY),
            ("1 month ago", now - 31 * DAY),
            ("last year", now - 365 * DAY),
            ("2 years ago", now - 730 * DAY),
        ];
        for &(s, want) in cases {
            assert_eq!(secs(s), want, "{s:?}");
        }
        // Relative-only strings keep the current time of day, including nanoseconds.
        assert_eq!(d("1 day"), at(now + DAY, NOW.nanos));
        assert_eq!(d("1.5 sec"), at(now + 1, NOW.nanos + 500_000_000));
        assert_eq!(d("1,5 secs"), at(now + 1, NOW.nanos + 500_000_000));
        assert_eq!(d("+1.5 seconds"), at(now + 1, NOW.nanos + 500_000_000));
        assert_eq!(d("-1.5 sec"), at(now - 2, NOW.nanos + 500_000_000));
        assert_eq!(d("1.5 sec ago"), at(now - 2, NOW.nanos + 500_000_000));
    }

    // Strings with no time of day and no relative item mean midnight.
    #[test]
    fn midnight_and_bare_times() {
        assert_eq!(d(""), at(MIDNIGHT, 0));
        assert_eq!(d(" "), at(MIDNIGHT, 0));
        assert_eq!(d("-"), at(MIDNIGHT, 0));
        assert_eq!(d("UTC"), at(MIDNIGHT, 0));
        assert_eq!(d("Z"), at(MIDNIGHT, 0));
        assert_eq!(secs("03:04:05"), MIDNIGHT + 11_045);
        assert_eq!(secs("03:04"), MIDNIGHT + 11_040);
        assert_eq!(d("3:04:05.25"), at(MIDNIGHT + 11_045, 250_000_000));
        assert_eq!(d("23:59:59.999999999"), at(MIDNIGHT + DAY - 1, 999_999_999));
        assert_eq!(secs("2026"), MIDNIGHT + 20 * 3600 + 26 * 60); // HHMM
        assert_eq!(secs("5"), MIDNIGHT + 5 * 3600);
        assert_eq!(secs("1 day 2026"), MIDNIGHT + DAY + 20 * 3600 + 26 * 60);
        assert_eq!(secs("1 next day"), MIDNIGHT + DAY + 3600);
        assert_eq!(secs("3pm"), MIDNIGHT + 15 * 3600);
        assert_eq!(secs("3 pm"), MIDNIGHT + 15 * 3600);
        assert_eq!(secs("3a.m."), MIDNIGHT + 3 * 3600);
        assert_eq!(secs("12am"), MIDNIGHT);
        assert_eq!(secs("12pm"), MIDNIGHT + 12 * 3600);
        assert_eq!(secs("12:30 am"), MIDNIGHT + 1800);
        assert_eq!(secs("12:30 pm"), MIDNIGHT + 12 * 3600 + 1800);
        assert_eq!(
            d("3:04:05.5 p.m."),
            at(MIDNIGHT + 15 * 3600 + 245, 500_000_000)
        );
        assert_eq!(secs("3:04:05 pm UTC"), MIDNIGHT + 15 * 3600 + 245);
        assert_eq!(secs("03:04:05 +1 1 day"), MIDNIGHT + 7445 + DAY);
    }

    #[test]
    fn date_plus_relative() {
        let cases: &[(&str, i64)] = &[
            ("2026-01-02 + 1 day", 1_767_398_400),
            ("2026-01-02 +1 day", 1_767_398_400),
            ("2026-01-02 next day", 1_767_398_400),
            ("2026-01-02 tomorrow", 1_767_398_400),
            ("2026-01-02 1 day ago", 1_767_225_600),
            ("2026-01-02 now", 1_767_312_000),
            ("2026-01-02 03:04:05 now", 1_767_323_045),
            ("2026-01-02 -", 1_767_312_000),
            ("2026-01-31 + 1 month", 1_772_496_000), // Feb 31 → Mar 3
            ("2026-03-31 1 month ago", 1_772_496_000), // Feb 31 → Mar 3
            ("2028-02-29 + 1 year", 1_867_017_600),  // → 2029-03-01
            ("2026-01-01 +1 year", 1_798_761_600),
        ];
        for &(s, want) in cases {
            assert_eq!(secs(s), want, "{s:?}");
        }
        // `date -d '1 years 2 months 3 days 4 hours 5 minutes 6 seconds ago'`: only the last
        // item is negated.
        let base = d("2026-11-06 13:32:52").map(|t| t.secs);
        assert_eq!(base, Ok(NOW.secs));
        assert_eq!(
            secs("2026-11-06 13:32:52 1 years 2 months 3 days 4 hours 5 minutes 6 seconds ago"),
            secs("2028-01-09 17:37:46")
        );
    }

    #[test]
    fn invalid() {
        for s in [
            "2026-13-01",
            "2026-02-30",
            "2026-00-10",
            "2026-01-00",
            "2026-01-02 24:00",
            "24:00",
            "2026-01-02 25:00",
            "2026-01-02 00:60",
            "2026-01-02 00:00:60",
            "13:00 pm",
            "0:30 am",
            "1 day ago ago",
            "now ago",
            "today ago",
            "yesterday ago",
            "ago",
            "next 2 days",
            "next 1 day",
            "2026-01-02 next",
            "last",
            "1.5 days",
            "1.5 min",
            "2026-01-02 2026-01-03",
            "03:04 03:05",
            "3 4",
            "03:04 2026",
            "2026-01-02 03:04 2027",
            "2026-01-02T03:04:05.Z",
            "2026-01-02 03:04:05.",
            "2026-01-02T",
            "2026-01-02 03:04:05 +25:00",
            "2026-01-02 03:04:05 +12345",
            "2026-01-02 03:04:05 UTC UTC",
            "2026-01-02 03:04:05 Z Z",
            "2026-01-02T03:04:05Z UTC",
            "2026-01-02 03:04:05 +02 UTC",
            "+5",
            "-5",
            "1 hr",
            "foo",
            "1 foo",
            "midnight",
            "noon",
            "DST",
            "pm",
            "2026-01-02 :",
            "99999999999999999999 days",
        ] {
            assert_eq!(d(s), Err(GnuParseError::Invalid), "{s:?}");
        }
    }

    /// The pinned zone files (vendor/tzdata/2026f), as `TZDIR`.
    fn zone(name: &str) -> Tz {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../vendor/tzdata/2026f");
        Tz::from_env_with_default(
            Some(std::ffi::OsStr::new(name)),
            Some(std::ffi::OsStr::new(dir)),
            std::path::Path::new("/nonexistent"),
        )
    }

    // `TZDIR=vendor/tzdata/2026f TZ=Z date -d STRING +%s` (GNU 9.4, glibc 2.39).
    #[test]
    fn zone_local_times() {
        let ny = zone("America/New_York");
        let cases: &[(&str, Option<i64>)] = &[
            // DST gap: the time does not occur
            ("2026-03-08 02:30", None),
            ("2026-03-08 03:00", Some(1_772_953_200)),
            // the repeated hour: glibc's search finds daylight time first...
            ("2026-11-01 01:30", Some(1_793_511_000)),
            // ...and a local abbreviation picks one
            ("2026-11-01 01:30 EDT", Some(1_793_511_000)),
            ("2026-11-01 01:30 EST", Some(1_793_514_600)),
            ("2026-11-01 01:30 EST DST", Some(1_793_511_000)),
            ("2026-07-01 EDT DST", Some(1_782_878_400)),
            // a local abbreviation of the wrong season makes the time invalid
            ("2026-01-15 12:00 EDT", None),
            ("2026-07-15 12:00 EST", None),
            // relative days keep the wall-clock time; landing in the gap is not checked
            ("2026-03-07 12:00 tomorrow", Some(1_772_985_600)),
            ("2026-03-07 02:30 tomorrow", Some(1_772_955_000)),
            // a time in the gap with an explicit zone is fine
            ("2026-03-08 02:30 UTC", Some(1_772_937_000)),
            ("1800-01-01", Some(-5_364_644_638)),
            // TZ="…" prefix
            ("TZ=\"Asia/Kolkata\" 2026-01-02 09:00", Some(1_767_324_600)),
            (
                "  TZ=\"Asia/Kolkata\"  2026-01-02 09:00",
                Some(1_767_324_600),
            ),
            ("TZ=\"Asia\\\\Kolkata\" 2026-01-02", Some(1_767_312_000)),
            ("TZ=\"Asia/Kolkata 2026-01-02", None),
        ];
        for &(s, want) in cases {
            let got = parse_gnu_date_zoned(s, NOW, ny).map(|t| t.secs);
            match want {
                Some(w) => assert_eq!(got, Ok(w), "{s:?}"),
                None => assert_eq!(got, Err(GnuParseError::Invalid), "{s:?}"),
            }
        }
        let p = |z: &str, s: &str| parse_gnu_date_zoned(s, NOW, zone(z)).map(|t| t.secs);
        assert_eq!(
            p("Australia/Lord_Howe", "2026-04-05 01:45"),
            Ok(1_775_315_700)
        );
        assert_eq!(
            p("Pacific/Apia", "2011-12-30 12:00"),
            Err(GnuParseError::Invalid)
        );
        assert_eq!(
            p("Europe/Dublin", "2026-07-15 12:00 IST"),
            Ok(1_784_113_200)
        );
        assert_eq!(
            p("Europe/Dublin", "2026-01-15 12:00 GMT"),
            Ok(1_768_478_400)
        );
    }

    #[test]
    fn unsupported() {
        for s in [
            "TZ=\"Europe/Paris\" 2026-01-02",
            "jan 2 2026",
            "monday",
            "1 mon",
            "next monday",
            "Sept 3",
            "1/2/2026",
            "2026-01-02 (comment)",
            "2026-01-02 03:04:05 J",
        ] {
            assert_eq!(d(s), Err(GnuParseError::Unsupported), "{s:?}");
        }
    }

    #[test]
    fn nanosecond_api() {
        let now_ns = 1_793_971_972_120_000_000;
        assert_eq!(
            parse_gnu_date("2026-01-02T03:04:05.5Z", now_ns, Tz::utc()),
            Ok(1_767_323_045_500_000_000)
        );
        assert_eq!(parse_gnu_date("now", now_ns, Tz::utc()), Ok(now_ns));
        assert_eq!(
            parse_gnu_date("@-1.5", now_ns, Tz::utc()),
            Ok(-1_500_000_000)
        );
        assert_eq!(
            parse_gnu_date("0001-01-01", now_ns, Tz::utc()),
            Err(GnuParseError::Overflow)
        );
        assert_eq!(
            parse_gnu_date("100000 years", now_ns, Tz::utc()),
            Err(GnuParseError::Overflow)
        );
        assert_eq!(
            Timestamp::from_nanos(-1),
            Timestamp {
                secs: -1,
                nanos: 999_999_999
            }
        );
        assert_eq!(
            Timestamp {
                secs: i64::MAX,
                nanos: 0
            }
            .to_nanos(),
            None
        );
        // `date -d '100000 years'` works in GNU and in the Timestamp API.
        assert!(d("100000 years").is_ok_and(|t| t.secs > 3_000_000_000_000));
    }
}
