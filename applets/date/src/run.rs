use crate::args::{DateArgs, Display, Print, SetClock, When};
use crate::bytes;
use crate::schema::DATE;
use gvnix_applet_api::gnu::{self, GnuParseError, Tz};
use gvnix_applet_api::prelude::*;

/// What `run()` does, in the order of GNU `main()` (date.c:396-647): find the instant,
/// then write it once per date.
///
/// Every date becomes one row of `coreutils.date@1` (spec card §4) — the instant in
/// `time`, this run's format applied to it in `text` — and `text::DateText` writes that
/// text as a line, so the text and the rows describe the same event once. Nothing is
/// buffered: `-f` streams its file a line at a time and emits as it goes.
pub fn run(a: &DateArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    match a {
        // `--help`/`--version`: print and succeed. glibc exits from inside its option
        // loop, so nothing else is looked at. The text is ours (NOTES.md).
        DateArgs::Display(d) => {
            let text = match d {
                Display::Help => crate::args::help_text(),
                Display::Version => crate::args::version_text(),
            };
            io.out().bytes(text.as_bytes());
            Ok(io.status())
        }
        DateArgs::SetClock(s) => set_clock(s, ctx, io),
        DateArgs::Print(p) => print(p, ctx, io),
    }
}

/// The zone to read and write in. `-u` does what GNU does with `TZ=UTC0` (date.c:484-490),
/// so it is UTC with the abbreviation `UTC`; otherwise it is the run's zone, which
/// `ctx.tz()` reads from `TZ`, `TZDIR` and `/etc/localtime` the way glibc 2.39 does
/// (api-0.92, 04 §Helpers): zone files, POSIX strings with DST rules, and glibc's
/// fallbacks. Every date below is then printed with the offset and abbreviation in effect
/// at *that* instant, which is what `format_gnu_time*` does.
fn zone(utc: bool, ctx: &RunCtx) -> Tz {
    if utc { Tz::utc() } else { ctx.tz() }
}

/// The bytes of one date under one format: the core's gnulib `strftime`, with `date`'s own
/// `%-N` rewrite already applied to a `+FORMAT` (`args::adjust_resolution`).
fn render(fmt: &[u8], ts: gnu::Timestamp, tz: Tz) -> Vec<u8> {
    match std::str::from_utf8(fmt) {
        Ok(s) => gnu::format_gnu_time_ts(s, ts, tz).into_bytes(),
        // A format with bytes that are not valid UTF-8: those bytes are literals (GNU
        // copies them, and no conversion of this locale is a non-UTF-8 byte), so they go
        // through `bytes` and back, one for one.
        Err(_) => {
            let mapped = bytes::to_text(fmt);
            bytes::to_bytes(&gnu::format_gnu_time_ts(&mapped, ts, tz))
        }
    }
}

/// glibc's `localtime_rz` fails when the year no longer fits the `int` of `struct tm`
/// (`tm_year = year - 1900`), and GNU turns that into `time %s is out of range`
/// (date.c:673-676) instead of printing. The two bounds are the first second of
/// `INT_MIN + 1900` and the first of `INT_MAX + 1900`; the test re-derives them.
const LOCAL_SECS_MIN: i64 = -67_768_040_609_740_800;
const LOCAL_SECS_MAX: i64 = 67_768_036_191_676_800;

/// Whether `ts` still has a broken-down local time in `tz`. The offset used is the one that
/// zone has *at that instant* (`localtime_rz` breaks the time down there and then), so a
/// zone with DST moves the boundary twice, at each of its transitions.
fn in_range(ts: gnu::Timestamp, tz: Tz) -> bool {
    let local = i128::from(ts.secs) + i128::from(tz.offset_at(ts.secs));
    (i128::from(LOCAL_SECS_MIN)..i128::from(LOCAL_SECS_MAX)).contains(&local)
}

/// What writing one date came to.
#[derive(PartialEq, Eq)]
enum Shown {
    /// The row reached the port.
    Done,
    /// Nothing was written, and the reason is already on the error port (GNU's
    /// `show_date` returns false; `batch_convert`/`main` turn that into status 1).
    Failed,
    /// Downstream stopped reading (04 §4): stop all work.
    Stop,
}

/// Writes one date, or reports why it cannot.
fn show(io: &mut StageIo, ts: gnu::Timestamp, fmt: &[u8], tz: Tz) -> Shown {
    if !in_range(ts, tz) {
        // date.c:673-676: `time %s is out of range`, quoting the seconds of the instant
        // (GNU's `timetostr (when.tv_sec, …)`).
        io.err_record(ErrRecord::new(
            crate::Date::META.name,
            format!("time {} is out of range", quote_arg(&ts.secs.to_string())),
        ));
        return Shown::Failed;
    }
    let text = render(fmt, ts, tz);
    let time = match ts.to_nanos() {
        // The schema's `time` is nanoseconds since the epoch (02 §2.1). An instant that
        // needs more than that — GNU prints years up to 2147485547 — has no value to put
        // there, and `Value::Null` is what the contract prescribes for a field with no
        // value; its text is still written. See NOTES.md.
        Some(ns) => Value::Time(ns),
        None => Value::Null,
    };
    if io
        .out()
        .row()
        .set(DATE::TIME, time)
        .set(DATE::TEXT, Value::from_bytes(&text))
        .emit()
        == Flow::Stop
    {
        Shown::Stop
    } else {
        Shown::Done
    }
}

/// The single-date paths: `-d`, `-r`, and plain `date`.
fn print(p: &Print, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    let tz = zone(p.utc, ctx);
    let fmt = p.format.strftime();
    let now = gnu::Timestamp::from_nanos(ctx.now());
    match &p.when {
        When::Now => {
            show(io, now, fmt, tz);
        }
        When::Date(s) => {
            if let Some(ts) = parse_date(s, now, tz, io) {
                show(io, ts, fmt, tz);
            }
        }
        When::Reference(f) => {
            // date.c:610-613: `stat` fails → tell why, then exit. GNU's message is
            // `date: FILE: <strerror>` with `quotef` quoting: `soft_error`, exactly.
            match ctx.fs().metadata(Path::new(f), true) {
                Err(e) => {
                    io.soft_error(Path::new(f), &e);
                }
                Ok(m) => match m.mtime {
                    Some(ns) => {
                        show(io, gnu::Timestamp::from_nanos(ns), fmt, tz);
                    }
                    // Every platform in the pilot reports an mtime; with none there is no
                    // instant to print.
                    None => {
                        io.err_record(ErrRecord::new(
                            crate::Date::META.name,
                            format!(
                                "{}: no modification time",
                                quote_name(f, QuoteStyle::ShellEscape)
                            ),
                        ));
                        io.set_failed(1);
                    }
                },
            }
        }
        When::File(f) => return batch(f, p, ctx, io),
    }
    Ok(io.status())
}

/// `-f DATEFILE`: one date per line (date.c:338-392, `batch_convert`).
///
/// A line that cannot be parsed is a diagnostic and the next line is read anyway, so the
/// run ends with status 1 having printed the dates it could. An open or a read failure is
/// fatal, as GNU's `error (EXIT_FAILURE, …)` is.
fn batch(f: &OsString, p: &Print, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    let tz = zone(p.utc, ctx);
    let fmt = p.format.strftime();
    // `-f -` is the stage input (GNU's `input_filename = "standard input"`); every other
    // name is opened through the policy by `open_operands`, and only one at a time.
    let mut ops = io.open_operands(ctx, std::slice::from_ref(f));
    let mut op = match ops.next() {
        None => return Ok(io.status()),
        Some(Err(e)) => {
            io.soft_error(e.path(), e.io());
            return Ok(io.status());
        }
        Some(Ok(op)) => op,
    };
    let name: Option<String> = op
        .is_stdin()
        // GNU names the stage input `standard input` in its diagnostics (date.c:347-350).
        .then(|| "standard input".to_string());
    let now = gnu::Timestamp::from_nanos(ctx.now());
    let mut lines = op.input.lines(b'\n');
    while let Some(line) = lines.next_line() {
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        let line = match line {
            Ok(l) => l,
            Err(e) => {
                // date.c:365-367: `<file>: read error`, then exit. `error (EXIT_FAILURE,
                // errno, …)` appends the strerror, as `soft_error` does.
                let path = name
                    .clone()
                    .unwrap_or_else(|| op.name.to_string_lossy().into_owned()); // lint: allow(lossy) message only
                io.err_record(
                    ErrRecord::new(
                        crate::Date::META.name,
                        format!(
                            "{}: read error: {}",
                            quote_name(OsStr::new(&path), QuoteStyle::ShellEscape),
                            error_text(&e)
                        ),
                    )
                    .io(&e),
                );
                return Ok(io.status());
            }
        };
        // The line as GNU passes it: the terminating newline is not part of it, and a
        // trailing `\r` of CRLF input is left in, where the lexer ignores it (measured:
        // `printf '2020-01-01\r\n' | date -f -` prints the date).
        if let Some(ts) = parse_date(&crate::platform::os_from_bytes(line), now, tz, io)
            && show(io, ts, fmt, tz) == Shown::Stop
        {
            return Ok(Status::OK);
        }
    }
    Ok(io.status())
}

/// A date string: the instant, or nothing after reporting why not.
///
/// `parse_gnu_date_zoned` is the core's whole GNU parser (04 §Helpers), so the run's zone is
/// what makes `2026-03-08 02:30` in New York an invalid date and `TZ="Asia/Kolkata" 09:00`
/// a valid one. `Invalid` is GNU's
/// `invalid date ‘…’` — date.c:631-632 for one date and `batch_convert`'s date.c:371-378 for a
/// line, the same words either way, and status 1. A string that is not valid UTF-8 cannot
/// be anything else: GNU's own lexer rejects every non-ASCII byte, so an invalid byte *is*
/// an unparseable date (measured: `date -d "$(printf 'a\377b')"` reports
/// `invalid date ‘a\377b’`).
fn parse_date(s: &OsStr, now: gnu::Timestamp, tz: Tz, io: &mut StageIo) -> Option<gnu::Timestamp> {
    let text = match std::str::from_utf8(s.as_encoded_bytes()) {
        Ok(t) => t,
        Err(_) => {
            invalid_date(io, s);
            return None;
        }
    };
    // `parse_gnu_date_zoned` is the whole of GNU's parser (api-0.92): a `TZ="…"` prefix in
    // the string names the zone for the rest of it, the local zone's own abbreviations pick
    // a side of the repeated hour, and a local time in a DST gap is `Invalid`, as GNU's
    // `mktime_ok` makes it.
    match gnu::parse_gnu_date_zoned(text, now, tz) {
        Ok(ts) => Some(ts),
        Err(GnuParseError::Unsupported) => {
            // Reachable for a `-f` line only: an out-of-scope `-d`/`-s` string is refused in
            // `args::parse` (04:342 maps `Unsupported` to `UsageError::unsupported`; spec card
            // §3 puts those forms out of scope). Said in the core's words for a thing gvnix does
            // not do yet, naming the `-d` form it is: `-f` lines are "like --date" (GNU's own
            // help), so they are named the same way.
            io.err_record(ErrRecord::new(
                crate::Date::META.name,
                format!("option '-d {text}' is not supported by gvnix yet"),
            ));
            None
        }
        Err(_) => {
            // `Invalid`, and `Overflow` where the value leaves i64 seconds — GNU's parser
            // rejects those too (`date -d '100000000000000000000 years'`).
            invalid_date(io, s);
            None
        }
    }
}

fn invalid_date(io: &mut StageIo, s: &OsStr) {
    io.err_record(ErrRecord::new(
        crate::Date::META.name,
        format!("invalid date {}", quote_name(s, QuoteStyle::Locale)),
    ));
}

/// `-s STRING` and the bare `[MMDDhhmm[[CC]YY][.ss]]` operand: GNU reads the new clock
/// first (an unparseable string is `invalid date`, exactly as for `-d`), then calls
/// `settime` — for which the core has no API (CONTRACT_REQUEST.md §1). Refused there, with
/// the status GNU's failed `clock_settime` gives (1) and no clock changed.
fn set_clock(s: &SetClock, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    let tz = zone(s.utc, ctx);
    let now = gnu::Timestamp::from_nanos(ctx.now());
    if s.posix_operand {
        if posix_time(s.string.as_encoded_bytes(), now, tz).is_none() {
            invalid_date(io, &s.string);
            return Ok(io.status());
        }
    } else if parse_date(&s.string, now, tz, io).is_none() {
        return Ok(io.status());
    }
    io.err_record(ErrRecord::new(
        crate::Date::META.name,
        // The core's own wording for an option it does not implement yet
        // (`UsageError::unsupported`), identical for both spellings of the form.
        "option '-s' is not supported by gvnix yet".to_string(),
    ));
    Ok(io.status())
}

// ---------------------------------------------------------------------------------
// GNU's `[MMDDhhmm[[CC]YY][.ss]]` — gnulib lib/posixtm.c, as date.c:594-597 calls it with
// PDS_TRAILING_YEAR | PDS_CENTURY | PDS_SECONDS.
// ---------------------------------------------------------------------------------

// upstream: none — uutils' date has no second usage line; its `uumain` never looks at a
// bare operand. This is `posix_time_parse` and `year` for those syntax bits
// (lib/posixtm.c:48-166), written against that source; the round-trip check that rejects
// Sep 31, 25:61 and a time in a DST gap (posixtm.c:180-205) is the core's
// `Tz::local_to_utc`.
fn posix_time(b: &[u8], now: gnu::Timestamp, tz: Tz) -> Option<gnu::Timestamp> {
    // PDS_SECONDS: an optional `.ss`, and nothing else after it (posixtm.c:84-91).
    let (digits, sec) = match b.iter().position(|&c| c == b'.') {
        Some(i) if b.len() - i == 3 && b[i + 1].is_ascii_digit() && b[i + 2].is_ascii_digit() => (
            &b[..i],
            i64::from(b[i + 1] - b'0') * 10 + i64::from(b[i + 2] - b'0'),
        ),
        Some(_) => return None,
        None => (b, 0),
    };
    // 8, 10 or 12 digits, nothing else (posixtm.c:93-101).
    let n = digits.len();
    if !(8..=12).contains(&n) || n % 2 != 0 || !digits.iter().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let pair =
        |i: usize| i64::from(digits[2 * i] - b'0') * 10 + i64::from(digits[2 * i + 1] - b'0');
    let (mon, mday, hour, min) = (pair(0), pair(1), pair(2), pair(3));
    // The trailing year: none (the current one), two digits, or century and year
    // (`year`, posixtm.c:48-83 — PDS_CENTURY set, PDS_PRE_2000 not, so 00-68 means
    // 2000-2068 and 69-99 the previous century).
    let year = match n / 2 - 4 {
        0 => current_year(now, tz)?,
        1 => {
            let yy = pair(4);
            if yy <= 68 { 2000 + yy } else { 1900 + yy }
        }
        _ => pair(4) * 100 + pair(5),
    };
    if !(1..=12).contains(&mon) || !(0..=23).contains(&hour) || !(0..=59).contains(&min) {
        return None;
    }
    // `mktime` (tm_isdst = -1) then rejects anything that does not round-trip — month 13,
    // day 32, hour 25, Feb 30, and a time the zone skips, like 02:30 on a spring-forward
    // day — and allows a 60th second, standing for the one after it (posixtm.c:180-205).
    // `Tz::local_to_utc` is that search and that check (04 §Helpers: "GNU's `mktime_ok`").
    let (sec, extra) = if sec == 60 { (59, 1) } else { (sec, 0) };
    let t = gnu::CivilTime {
        year,
        month: mon,
        day: mday,
        hour,
        minute: min,
        second: sec,
    };
    let secs = tz.local_to_utc(t, None)?.checked_add(extra)?;
    Some(gnu::Timestamp { secs, nanos: 0 })
}

/// The current local year, as `year ()` takes it from `localtime` (posixtm.c:69-78).
fn current_year(now: gnu::Timestamp, tz: Tz) -> Option<i64> {
    std::str::from_utf8(&render(b"%Y", now, tz))
        .ok()?
        .parse()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::testing;

    /// Howard Hinnant's `days_from_civil`, as an independent oracle for the bounds — the
    /// same algorithm the core's private calendar uses, written out here so a changed
    /// constant is a failing test rather than a silent difference from GNU.
    fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
        let y = y + (m - 1).div_euclid(12);
        let m = (m - 1).rem_euclid(12) + 1;
        let y = if m <= 2 { y - 1 } else { y };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let mp = (m + 9) % 12;
        let doy = (153 * mp + 2) / 5;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468 + (d - 1)
    }

    /// The two bounds glibc's `struct tm` imposes. Measured against GNU:
    /// `cargo xtask gnu-run date -- -d @67768036160140800 +%Y` prints `2147485547`,
    /// `cargo xtask gnu-run date -- -d @67768036191676800 +%F` says it is out of range,
    /// and the negative side matches at `-67768040609740800` and one second below it.
    #[test]
    fn the_out_of_range_bounds_are_gnus() {
        assert_eq!(
            LOCAL_SECS_MIN,
            days_from_civil(i64::from(i32::MIN) + 1900, 1, 1) * 86_400
        );
        // The bounds are the first second of the first year that is *out* of range above
        // and of the first that is in range below: `tm_year = year - 1900` in an `int`.
        assert_eq!(
            LOCAL_SECS_MAX,
            days_from_civil(i64::from(i32::MAX) + 1901, 1, 1) * 86_400
        );
        let ts = |s: i64| gnu::Timestamp { secs: s, nanos: 0 };
        assert!(in_range(ts(LOCAL_SECS_MIN), Tz::utc()));
        assert!(!in_range(ts(LOCAL_SECS_MIN - 1), Tz::utc()));
        assert!(in_range(ts(LOCAL_SECS_MAX - 1), Tz::utc()));
        assert!(!in_range(ts(LOCAL_SECS_MAX), Tz::utc()));
        // The *local* time is what glibc breaks down, so the zone moves the boundary
        // (date.c:662 calls `localtime_rz (tz, &when.tv_sec, …)`).
        let est = Tz::parse("EST5").expect("tz");
        assert!(in_range(ts(LOCAL_SECS_MIN + 18_000), est));
        assert!(!in_range(ts(LOCAL_SECS_MIN + 18_000 - 1), est));
        // A year inside the range is printed, with GNU's `%F` spelling of a big one.
        let out = testing::run::<crate::Date>(&["-d", "@99999999999999", "--iso-8601=date"], b"");
        assert_eq!(out.code, 0);
        assert_eq!(out.stdout, b"3170843-11-07\n");
        // And outside it is the diagnostic, not a line.
        let out = testing::run::<crate::Date>(&["-d", "@999999999999999999", "+%F"], b"");
        assert_eq!(out.code, 1);
        assert_eq!(out.stdout, b"");
        assert_eq!(
            out.stderr,
            "date: time ‘999999999999999999’ is out of range\n".as_bytes()
        );
    }

    /// `[MMDDhhmm[[CC]YY][.ss]]` (gnulib posixtm.c). Measured:
    /// `cargo xtask gnu-run date -- 01020304` prints Jan 2 03:04 of the current year and
    /// `cargo xtask gnu-run date -- 0102030426` the same of 2026, each with GNU's own
    /// `cannot set date` because the container cannot set it either.
    #[test]
    fn the_posix_operand_forms() {
        let now = gnu::Timestamp {
            secs: 1_767_225_600,
            nanos: 0,
        }; // 2026-01-01 00:00 UTC, the test clock
        let p = |s: &str| posix_time(s.as_bytes(), now, Tz::utc()).map(|t| t.secs);
        // 8 digits: the current year.
        assert_eq!(p("01020304"), Some(1_767_323_040));
        // 10 digits: two-digit year, 00-68 in this century and 69-99 in the last.
        assert_eq!(p("0102030426"), Some(1_767_323_040));
        assert_eq!(p("0102030468"), Some(3_092_699_040)); // 2068-01-02 03:04
        assert_eq!(p("0102030499"), Some(915_246_240)); // 1999-01-02 03:04
        // 12 digits: century and year.
        assert_eq!(p("010203042026"), Some(1_767_323_040));
        assert_eq!(p("010203041969"), Some(-31_438_560)); // 1969-01-02 03:04
        // `.ss` with PDS_SECONDS: exactly two digits.
        assert_eq!(p("01020304.07"), Some(1_767_323_047));
        // A 60th second stands for the one after it.
        assert_eq!(p("01020304.60"), Some(1_767_323_100)); // 03:05:00, as GNU prints
        // The zone decides both the seconds and — as `year ()` does, reading `localtime`
        // (posixtm.c:69-78) — the year an 8-digit operand means: at the pinned instant
        // 2026-01-01T00:00:00Z, `TZ=EST5` is still 2025.
        let est = Tz::parse("EST5").expect("tz");
        assert_eq!(
            posix_time(b"01020304", now, est).map(|t| t.secs),
            Some(1_735_805_040)
        );
        assert_eq!(
            posix_time(b"010203042026", now, est).map(|t| t.secs),
            Some(1_767_323_040 + 18_000)
        );
        for bad in [
            "",
            "1",
            "12",
            "123",
            "1234",
            "12345",
            "123456",
            "1234567",
            "123456789",
            "1234567890123",
            "010a0304",
            "a1020304",
            "13020304",
            "00020304",
            "01000304",
            "01320304",
            "02300304",
            "02290304",
            "01022404",
            "01020360",
            "-1020304",
            "01020304 +1",
            "0 1020304",
            "01020304.7",
            "01020304.077",
            "01020304.",
            "+01020304",
        ] {
            assert_eq!(p(bad), None, "{bad:?}");
        }
        // 2024 is a leap year: the same day and month is accepted with the year written.
        assert_eq!(p("022903042024"), Some(1_709_175_840));
    }

    /// A date string that leaves i64 seconds, and one that is not UTF-8: GNU rejects both
    /// as invalid dates (measured: `date -d @99999999999999999999`,
    /// `date -d "$(printf 'a\377b')"`).
    #[test]
    fn unparseable_date_strings() {
        for s in [
            "@99999999999999999999",
            "100000000000000000000 years",
            "garbage",
        ] {
            let out = testing::run::<crate::Date>(&["-u", "-d", s], b"");
            assert_eq!(out.code, 1, "{s}");
            assert_eq!(
                out.stderr,
                format!("date: invalid date ‘{s}’\n").as_bytes(),
                "{s}"
            );
        }
        let out = testing::run::<crate::Date>(&["-d", "\u{fffd}"], b"");
        assert_eq!(out.code, 1);
        assert!(
            out.stderr.starts_with(b"date: invalid date "),
            "{:?}",
            out.stderr
        );
    }

    /// A `-d` form of the pilot's out-of-scope set is named as unsupported (spec card §3).
    /// A `TZ="Zone"` prefix is **not** one of those forms since api-0.92 (the test below);
    /// with one in front, the form behind it is still out of scope.
    #[test]
    fn out_of_scope_date_forms() {
        // `-d` and `-s` are refused where the string is known: `UsageError::unsupported`, as
        // docs/04-linkage-contract.md:341 asks, so the refusal carries the `Try` line like
        // every other out-of-scope refusal.
        for s in ["next monday", "1/2/2026", "may 1", "TZ=\"UTC\" next monday"] {
            let out = testing::run::<crate::Date>(&["-u", "-d", s], b"");
            assert_eq!(out.code, 1, "{s}");
            assert_eq!(
                out.stderr,
                format!(
                    "date: option '-d {s}' is not supported by gvnix yet\n\
                     Try 'date --help' for more information.\n"
                )
                .as_bytes(),
                "{s}"
            );
            assert_eq!(out.stdout, b"", "{s}");
        }
        // A `-f` line cannot be refused at parse time: the file is read during the run and
        // GNU reports a bad line and carries on (date.c:360-382). That refusal is the run
        // path's, without the `Try` line.
        let out =
            testing::run::<crate::Date>(&["-u", "-f", "-", "+%s"], b"next monday\n2020-01-01\n");
        assert_eq!(out.code, 1);
        assert_eq!(
            out.stderr,
            "date: option '-d next monday' is not supported by gvnix yet\n".as_bytes()
        );
        assert_eq!(out.stdout, "1577836800\n".as_bytes());
    }

    /// The clock forms: an unparseable string is GNU's `invalid date`; a parseable one is
    /// refused, with status 1 like GNU's failed `settime` in the reference container.
    #[test]
    fn the_clock_forms() {
        let out = testing::run::<crate::Date>(&["-s", "garbage"], b"");
        assert_eq!(out.code, 1);
        assert_eq!(out.stderr, "date: invalid date ‘garbage’\n".as_bytes());
        let out = testing::run::<crate::Date>(&["-s", "2020-01-01"], b"");
        assert_eq!(out.code, 1);
        assert_eq!(
            out.stderr,
            "date: option '-s' is not supported by gvnix yet\n".as_bytes()
        );
        assert_eq!(out.stdout, b"");
        let out = testing::run::<crate::Date>(&["123"], b"");
        assert_eq!(out.stderr, "date: invalid date ‘123’\n".as_bytes());
        let out = testing::run::<crate::Date>(&["01020304"], b"");
        assert_eq!(out.code, 1);
        assert_eq!(
            out.stderr,
            "date: option '-s' is not supported by gvnix yet\n".as_bytes()
        );
    }

    /// `-r` reads the file's mtime; a missing file is GNU's fatal message, and the
    /// instant is the file's, not the clock's.
    #[test]
    fn reference_files() {
        let dir = std::env::temp_dir().join("gvnix-date-test-r");
        std::fs::create_dir_all(&dir).expect("mkdir");
        let f = dir.join("ref");
        std::fs::write(&f, b"x").expect("write");
        let out = testing::run::<crate::Date>(&["-u", "-r", f.to_str().expect("utf8"), "+%s"], b"");
        assert_eq!(out.code, 0, "{}", String::from_utf8_lossy(&out.stderr));
        let got: i64 = std::str::from_utf8(&out.stdout)
            .expect("text")
            .trim()
            .parse()
            .expect("secs");
        assert!(got > 1_700_000_000 && got < 4_000_000_000, "{got}");
        let out = testing::run::<crate::Date>(&["-u", "-r", "/no/such/file", "+%s"], b"");
        assert_eq!(out.code, 1);
        assert_eq!(
            out.stderr,
            b"date: /no/such/file: No such file or directory\n"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `-f` streams: the dates that parse are printed, the rest are diagnostics, and the
    /// run ends with status 1 (date.c:360-390).
    #[test]
    fn batch_continues_after_a_bad_line() {
        let out = testing::run::<crate::Date>(&["-u", "-f", "-", "+%s"], b"garbage\n2020-01-01\n");
        assert_eq!(out.code, 1);
        assert_eq!(out.stdout, b"1577836800\n");
        assert_eq!(out.stderr, "date: invalid date ‘garbage’\n".as_bytes());

        // A last line with no terminator is a line, and empty lines are dates: GNU reads
        // them as midnight today (measured: `printf "\n \n" | date -f -` prints two).
        let out = testing::run::<crate::Date>(&["-u", "-f", "-", "+%s"], b"2020-01-01");
        assert_eq!(out.stdout, b"1577836800\n");
        assert_eq!(out.code, 0);
        let out = testing::run::<crate::Date>(&["-u", "-f", "-", "+%s"], b"\n \n");
        assert_eq!(out.stdout, b"1767225600\n1767225600\n");
        // CRLF: the `\r` is part of the line and the lexer ignores it; a line that fails
        // is quoted with the `\r` visible, as GNU's `quote` does.
        let out = testing::run::<crate::Date>(&["-u", "-f", "-", "+%s"], b"garbage\r\n");
        assert_eq!(out.stderr, "date: invalid date ‘garbage\\r’\n".as_bytes());
        // An empty file writes nothing and succeeds.
        let out = testing::run::<crate::Date>(&["-u", "-f", "-"], b"");
        assert_eq!(out.code, 0);
        assert_eq!(out.stdout, b"");
    }

    /// `-f` of a missing file is fatal (date.c:354-357) — GNU's `quotef` form, which is
    /// what `soft_error` writes.
    #[test]
    fn batch_open_errors() {
        let out = testing::run::<crate::Date>(&["-u", "-f", "/no/such/datefile"], b"");
        assert_eq!(out.code, 1);
        assert_eq!(
            out.stderr,
            b"date: /no/such/datefile: No such file or directory\n"
        );
        let out = testing::run::<crate::Date>(&["-u", "-f", "/tmp"], b"");
        assert_eq!(out.code, 1);
        assert_eq!(
            out.stderr,
            b"date: /tmp: read error: Is a directory\n",
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// The `-u` switch and `TZ`: `-u` is UTC with the abbreviation `UTC` (GNU's
    /// `putenv ("TZ=UTC0")`), and a fixed-offset `TZ` is honoured for both reading and
    /// writing.
    #[test]
    fn zones() {
        let out = testing::run::<crate::Date>(&["-u", "+%Z %z"], b"");
        assert_eq!(out.stdout, b"UTC +0000\n");
        let out = testing::run_env::<crate::Date>(
            &["+%Z %z", "-d", "2020-01-01 03:04:05"],
            b"",
            &[("TZ", "EST5")],
        );
        assert_eq!(out.stdout, b"EST -0500\n");
        assert_eq!(out.code, 0);
        // `-d … -u`: the string is read in UTC too (date.c:488 sets TZ before parsing).
        let out = testing::run::<crate::Date>(&["-u", "-d", "2020-01-01 00:00:00", "+%s"], b"");
        assert_eq!(out.stdout, b"1577836800\n");
    }

    /// `TZ="Zone"` at the start of a date string names the zone the rest of it is read in
    /// (`parse_gnu_date_zoned`, 04 §Helpers): the prefix is in scope since api-0.92, and
    /// what follows is still parsed by the pilot's rules. The instants are the reference's,
    /// measured with `cargo xtask gnu-run date -- -d 'TZ="Zone" …' +%s` in the same image.
    #[test]
    fn a_tz_prefix_names_the_zone() {
        for (zone, secs) in [
            ("UTC", "1577880000"),
            ("Asia/Kolkata", "1577860200"), // +05:30, no DST
            ("Etc/GMT-14", "1577829600"),   // the fixed zone that is UTC+14
        ] {
            let s = format!("TZ=\"{zone}\" 2020-01-01 12:00");
            let out = testing::run::<crate::Date>(&["-d", &s, "+%s"], b"");
            assert_eq!(out.code, 0, "{zone}");
            assert_eq!(out.stdout, format!("{secs}\n").as_bytes(), "{zone}");
        }
        // The prefix wins over `TZ` in the environment, and is resolved against its `TZDIR`.
        let out = testing::run_env::<crate::Date>(
            &["-d", "TZ=\"Asia/Kolkata\" 2026-01-02 09:00", "+%s"],
            b"",
            &tzdir("America/New_York"),
        );
        assert_eq!(out.code, 0);
        assert_eq!(out.stdout, b"1767324600\n"); // the recorded golden `date-d-tz-prefix-*`
        // Not a zone name, and not quoted: not a prefix at all, and the word is parsed where
        // it stands — GNU rejects both spellings as invalid (`TZ=America/New_York 2026-01-01` is
        // a gnu-diff row and an unterminated quote is the next one; `TZ=now` is checked here).
        for s in ["TZ=now", "TZ=America/New_York 2026-01-01"] {
            let out = testing::run::<crate::Date>(&["-d", s, "+%s"], b"");
            assert_eq!(out.code, 1, "{s}");
            assert_eq!(
                out.stderr,
                format!("date: invalid date \u{2018}{s}\u{2019}\n").as_bytes(),
                "{s}"
            );
        }
    }

    /// A zone named in `TZ` is read from the files `TZDIR` points at — the pinned
    /// `vendor/tzdata/2026f`, the same tree the reference container is given at
    /// `/usr/share/zoneinfo` (`xtask/src/exec.rs:129`, `xtask/src/slots.rs:75-79`). It
    /// decides the offset and the abbreviation of an instant, and what a local time the zone
    /// has no single answer for means. Every value here is the reference's: the recorded
    /// goldens of text.yaml's zone block, except the `-u` pair, which the runner cannot
    /// compare and which that block's comment explains.
    #[test]
    fn the_run_zone_is_ctx_tz() {
        let ny = tzdir("America/New_York");
        // The same instant on each side of the zone's own transition: `format_gnu_time*`
        // answers per instant (04 §Helpers, the `Tz` row), not per run.
        for (inst, want) in [
            ("1782907200", "2026-07-01 08:00:00 -0400 EDT"),
            ("1768478400", "2026-01-15 07:00:00 -0500 EST"),
        ] {
            let out = testing::run_env::<crate::Date>(
                &["-d", &format!("@{inst}"), "+%F %T %z %Z"],
                b"",
                &ny,
            );
            assert_eq!(out.code, 0, "{inst}");
            assert_eq!(out.stdout, format!("{want}\n").as_bytes(), "{inst}");
        }
        // `-u` replaces the run's zone with `TZ=UTC0` (date.c:484-490). Measured in the
        // reference image without libfaketime; with it, GNU keeps the zone the process
        // started with, which is the runner's answer and not GNU's.
        let out =
            testing::run_env::<crate::Date>(&["-u", "-d", "@1768478400", "+%F %T %z %Z"], b"", &ny);
        assert_eq!(out.code, 0);
        assert_eq!(out.stdout, b"2026-01-15 12:00:00 +0000 UTC\n");
        // A local time in the zone's DST gap has no instant, so GNU's `mktime_ok`
        // round-trip fails: an invalid date, for `-d`, for a `-f` line, and for the POSIX
        // operand, which goes through the same `mktime` (lib/posixtm.c:180-205).
        let invalid = |out: testing::RunOutput, s: &str| {
            assert_eq!(out.code, 1, "{s}");
            assert_eq!(out.stdout, b"", "{s}");
            assert_eq!(
                out.stderr,
                format!("date: invalid date \u{2018}{s}\u{2019}\n").as_bytes(),
                "{s}"
            );
        };
        invalid(
            testing::run_env::<crate::Date>(&["-d", "2026-03-08 02:30", "+%s"], b"", &ny),
            "2026-03-08 02:30",
        );
        invalid(
            testing::run_env::<crate::Date>(&["0308023026"], b"", &ny),
            "0308023026",
        );
        invalid(
            testing::run_env::<crate::Date>(&["-d", "2026-01-15 12:00 EDT", "+%s"], b"", &ny),
            "2026-01-15 12:00 EDT",
        );
        // The hour the zone has twice, and the two names it goes by: the name in the string
        // picks a side; without one the answer is the zone's own `mktime`, which for New
        // York is the daylight instant — the instant GNU gives for the same string with
        // the zone named in it (the recorded golden `date-d-tz-repeat-ny-prefix`).
        for (s, want) in [
            ("2026-11-01 01:30 EST", "1793514600"),
            ("2026-11-01 01:30 EDT", "1793511000"),
        ] {
            let out = testing::run_env::<crate::Date>(&["-d", s, "+%s"], b"", &ny);
            assert_eq!(out.code, 0, "{s}");
            assert_eq!(out.stdout, format!("{want}\n").as_bytes(), "{s}");
        }
        let out = testing::run_env::<crate::Date>(
            &["-d", "TZ=\"America/New_York\" 2026-11-01 01:30", "+%s"],
            b"",
            &ny,
        );
        assert_eq!(out.code, 0);
        assert_eq!(out.stdout, b"1793511000\n");
        // A relative day keeps the wall time across the zone's transition, and the batch
        // path reads every line in that zone: both recorded goldens.
        let out =
            testing::run_env::<crate::Date>(&["-d", "2026-03-07 12:00 tomorrow", "+%s"], b"", &ny);
        assert_eq!(out.code, 0);
        assert_eq!(out.stdout, b"1772985600\n");
        let out = testing::run_env::<crate::Date>(
            &["-f", "-", "+%s"],
            b"2026-03-08 02:30\n2026-03-08 03:30\n",
            &ny,
        );
        assert_eq!(out.code, 1);
        assert_eq!(out.stdout, b"1772955000\n");
        assert_eq!(
            out.stderr,
            "date: invalid date \u{2018}2026-03-08 02:30\u{2019}\n".as_bytes()
        );
        // A name with no file behind it is glibc's fallback: Universal time, and `%Z`
        // prints the first word of the value (the recorded golden `date-tz-name-nowhere`).
        let out = testing::run_env::<crate::Date>(
            &["-d", "@1768478400", "+%F %T %z %Z"],
            b"",
            &tzdir("Asia/Nowhere"),
        );
        assert_eq!(out.code, 0);
        assert_eq!(out.stdout, b"2026-01-15 12:00:00 +0000 Asia\n");
        // A half-hour DST step, a zone whose name is not in any file but in the value, and
        // a name that needs a subdirectory: the offsets and abbreviations of the recorded
        // goldens `date-tz-lord-howe-standard`, `date-tz-posix-string-winter` and
        // `date-tz-ny-january`.
        for (zone, inst, want) in [
            (
                "Australia/Lord_Howe",
                "1781524800",
                "2026-06-15 22:30:00 +1030 +1030",
            ),
            (
                "Asia/Kolkata",
                "1768478400",
                "2026-01-15 17:30:00 +0530 IST",
            ),
            (
                "Europe/Dublin",
                "1768478400",
                "2026-01-15 12:00:00 +0000 GMT",
            ),
            (
                "EST5EDT,M3.2.0,M11.1.0",
                "1768478400",
                "2026-01-15 07:00:00 -0500 EST",
            ),
        ] {
            let out = testing::run_env::<crate::Date>(
                &["-d", &format!("@{inst}"), "+%F %T %z %Z"],
                b"",
                &tzdir(zone),
            );
            assert_eq!(out.code, 0, "{zone}");
            assert_eq!(out.stdout, format!("{want}\n").as_bytes(), "{zone}");
        }
    }

    /// `TZ` naming a zone of the pinned `TZDIR`, for the tests above.
    fn tzdir(zone: &str) -> [(&str, &str); 2] {
        [
            ("TZ", zone),
            (
                "TZDIR",
                concat!(env!("CARGO_MANIFEST_DIR"), "/../../vendor/tzdata/2026f"),
            ),
        ]
    }

    /// A format that is not valid UTF-8 keeps its bytes, and one with `%-N` is rewritten
    /// to the clock's resolution before formatting (date.c:311-329). Measured with
    /// `cargo xtask gnu-run date -- +%5$(printf '\377')` and `… +%-N -d @1.5`.
    #[test]
    fn formats_that_are_not_plain_text() {
        let out = testing::run::<crate::Date>(&["-u", "+a\u{e080}b", "-d", "@0"], b"");
        assert_eq!(
            out.stdout,
            "a\u{e080}b\n".as_bytes(),
            "valid UTF-8 is left alone"
        );
        let out = testing::run::<crate::Date>(&["-u", "-d", "@1.5", "+%-N"], b"");
        assert_eq!(out.stdout, b"500000000\n");
        // GNU pads `_` to the field, which for `%N` is nine digits (measured:
        // `date -u -d @1.5 +%_N` prints `5` and eight spaces).
        let out = testing::run::<crate::Date>(&["-u", "-d", "@1.5", "+%_N"], b"");
        assert_eq!(out.stdout, b"5        \n");
    }

    /// Every format option, applied to one instant, is the core's formatter on GNU's
    /// table (the values are the ones GNU 9.4 prints; see the golden cases).
    #[test]
    fn the_output_formats() {
        let at = |args: &[&str], out: &str| {
            let mut a = vec!["-u", "-d", "@1767323045"];
            a.extend(args.iter().copied());
            let r = testing::run::<crate::Date>(&a, b"");
            assert_eq!(r.code, 0, "{}", String::from_utf8_lossy(&r.stderr));
            assert_eq!(r.stdout, format!("{out}\n").as_bytes(), "{args:?}");
        };
        at(&["-I"], "2026-01-02");
        at(&["-Ihours"], "2026-01-02T03+00:00");
        at(&["-Iminutes"], "2026-01-02T03:04+00:00");
        at(&["-Iseconds"], "2026-01-02T03:04:05+00:00");
        at(&["-Ins"], "2026-01-02T03:04:05,000000000+00:00");
        at(&["--rfc-3339=date"], "2026-01-02");
        at(&["--rfc-3339=seconds"], "2026-01-02 03:04:05+00:00");
        at(&["--rfc-3339=ns"], "2026-01-02 03:04:05.000000000+00:00");
        at(&["-R"], "Fri, 02 Jan 2026 03:04:05 +0000");
        at(&[], "Fri Jan  2 03:04:05 UTC 2026");
        at(&["+%s"], "1767323045");
    }

    /// An instant with no nanosecond form still prints its text: `time` carries no value
    /// (02 §2.1, `Value::Null`) and the line is GNU's. The row values themselves under
    /// `--emit jsonl` are the G6 golden cases `date-jsonl` and `date-jsonl-far`; the
    /// in-process harness here renders through the text formatter.
    #[test]
    fn an_instant_without_a_nanosecond_form_still_prints() {
        let out = testing::run::<crate::Date>(&["-u", "-d", "@99999999999999", "+%Y"], b"");
        assert_eq!(out.code, 0, "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(out.stdout, b"3170843\n");
        // The seconds are still what was asked for.
        let out = testing::run::<crate::Date>(&["-u", "-d", "@99999999999999", "+%s"], b"");
        assert_eq!(out.stdout, b"99999999999999\n");
    }
}
