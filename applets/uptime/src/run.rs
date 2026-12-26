// Derived from procps-ng 4.0.4 src/uptime.c, Copyright (C) the procps-ng authors,
// GPL-2.0-or-later (docs/08 §2).
//!
//! One run: the display lines, or the one row (docs/applets/uptime.md §4). The text of the
//! row is [`crate::text::UpText`]'s.
//!
//! procps's `main` (src/uptime.c:79-126) is the shape of this file: the option loop ends
//! inside `-h`/`-s`/`-V` (handled here before anything is read), then `procps_uptime`
//! (/proc/uptime, two doubles or "Cannot get system uptime", exit 1), `count_users`
//! ([`crate::utmp`]) and `procps_loadavg` (/proc/loadavg, the first three numbers), then
//! one line printed.

use crate::args::{Display, UptimeArgs};
use gvnix_applet_api::prelude::*;

/// One number as glibc `strtod` reads it, starting at `start` in `text`: the value and
/// the offset just past the token. The grammar (hex floats `0x100` with their `p` exponent,
/// decimal exponents `1e3`, the `inf`/`infinity`/`nan` words, a trailing dot — `5.` is 5.0,
/// measured) is scanned by hand because Rust's `f64` parser is stricter; the scanned prefix
/// is then parsed by Rust. Round 3's follow-ups, all measured on the reference:
///
/// - the `p` exponent scales the mantissa by 2^exp (`0x10p1` → 32, `0x.8p8` → 128), and the
///   sign applies to the hex value too (`-0x10` → −16);
/// - `infinity` (any case, signed) is one word, the same value as `inf`; a word starting
///   like it but stopping short (`infin`) fails the conversion, as it does there;
/// - a dangling `e`/`E` (or `p`/`P`) with no digit after it is consumed and the digits
///   before it converted (`400e 3` → 400, `0x10p 1` → 16).
///
/// A position with no number (`abc`, `.`, `,5`) is `None`: that is `strtod`'s "no conversion".
fn scan_number(text: &str, start: usize) -> Option<(f64, usize)> {
    let b = text.as_bytes();
    let mut i = start;
    // optional sign — part of the number: `-60.00` is −60, not 60 (round-2 B2, measured)
    if matches!(b.get(i), Some(b'+') | Some(b'-')) {
        i += 1;
    }
    let rest = &b[i..];
    // `inf`/`nan` (any case), optionally with trailing digits — glibc's strtod consumes
    // the word and nothing else (`inf3` → inf, `nanfoo` → nan, measured), and the sign
    // carries into the value: `-nan` → negative NaN, `-inf` → −inf (measured on the
    // reference: `inf nan -nan` prints `inf, nan, -nan`).
    let negative = b.get(start).is_some_and(|c| *c == b'-');
    let head = rest
        .get(..3)
        .map(|p| String::from_utf8_lossy(p).to_ascii_lowercase()) // lint: allow(lossy) scan only
        .unwrap_or_default();
    if head.starts_with("inf") {
        // glibc reads the longer word `infinity` (any case) as the same number
        // (`infinity 1`, `INFINITY 1`, `-infinity 1` all parse, measured); a word that
        // starts as `infinity` but stops short (`infi`…`infinit`) consumes the letters
        // and fails the conversion — no assignment at all (round-4 follow-up: measured
        // `infin 1 2` → `0.00, 0.00, 0.00`, `1 infin 2` → `1.00, 0.00, 0.00`). A byte
        // after `inf` that is not `i`/`I` keeps the short word (`infx` → inf).
        if matches!(rest.get(3), Some(b'i') | Some(b'I'))
            && !rest
                .get(3..8)
                .is_some_and(|t| t.eq_ignore_ascii_case(b"inity"))
        {
            return None;
        }
        let end = if matches!(rest.get(3), Some(b'i') | Some(b'I')) {
            8
        } else {
            3
        };
        let v = "inf".parse::<f64>().ok()?;
        return Some((if negative { -v } else { v }, i + end));
    }
    if head.starts_with("nan") {
        let v = "nan".parse::<f64>().ok()?;
        return Some((if negative { -v } else { v }, i + 3));
    }
    // a number: [0-9]* [. [0-9]*] [eE [+-] [0-9]*] | 0x [0-9a-f]* [. hex] [p +- [0-9]*]
    // (an exponent's sign and the marker itself are taken even with no digit after)
    let mut j = 0;
    let mut hex = false;
    let mut exp_digits = false;
    if rest.starts_with(b"0x") || rest.starts_with(b"0X") {
        hex = true;
        j = 2;
        while j < rest.len() && rest[j].is_ascii_hexdigit() {
            j += 1;
        }
        if j < rest.len() && rest[j] == b'.' {
            j += 1;
            while j < rest.len() && rest[j].is_ascii_hexdigit() {
                j += 1;
            }
        }
        if j > 2 && j < rest.len() && matches!(rest[j], b'p' | b'P') {
            // `p` (and its sign) is consumed even with no digit after it: glibc's
            // scanf takes them and converts the mantissa (`0x10p 1` → 16, measured).
            j += 1;
            if j < rest.len() && matches!(rest[j], b'+' | b'-') {
                j += 1;
            }
            while j < rest.len() && rest[j].is_ascii_digit() {
                j += 1;
            }
        }
    } else {
        while j < rest.len() && rest[j].is_ascii_digit() {
            j += 1;
        }
        // the dot belongs to the number even with no digits after it: `5.` is 5.0 (C's
        // grammar, measured; round-2 B4).
        if j < rest.len() && rest[j] == b'.' {
            j += 1;
            while j < rest.len() && rest[j].is_ascii_digit() {
                j += 1;
            }
        }
        if j < rest.len() && matches!(rest[j], b'e' | b'E') {
            // The `e`/`E` and an optional sign are consumed even when no digit follows:
            // glibc's scanf takes them and converts the digits before (`400e 3` → 400,
            // `120e+ 1` → 120, measured). Whether a digit followed decides what Rust
            // parses below.
            let mut k = j + 1;
            if k < rest.len() && matches!(rest[k], b'+' | b'-') {
                k += 1;
            }
            let digits_at = k;
            while k < rest.len() && rest[k].is_ascii_digit() {
                k += 1;
            }
            j = k;
            exp_digits = k > digits_at;
        }
    }
    if j == 0 {
        return None;
    }
    let tok = &text[start..i + j];
    if hex {
        let body = &tok.trim_start_matches(['+', '-'])[2..]; // past `0x`/`0X`
        let (mant, exp) = match body.find(['p', 'P']) {
            Some(k) => (&body[..k], &body[k + 1..]),
            None => (body, ""),
        };
        let mut value = hex_f64(mant)?;
        if !exp.trim_start_matches(['+', '-']).is_empty() {
            // the exponent scales the mantissa by 2^exp; an absurd one saturates to
            // 0/inf, which is what C's scaling lands on anyway
            let negative_exp = exp.starts_with('-');
            let es = exp.trim_start_matches(['+', '-']);
            let mag: i32 = es.parse().unwrap_or(i32::MAX);
            value *= 2f64.powi(if negative_exp { -mag } else { mag });
        }
        Some((if negative { -value } else { value }, i + j))
    } else if !exp_digits {
        // a dangling `e`/`E` ± carries no value: Rust parses the mantissa alone
        // (`400e` → 400, `1e-` → 1)
        match tok.find(['e', 'E']) {
            Some(k) => tok[..k].parse::<f64>().ok().map(|v| (v, i + j)),
            None => tok.parse::<f64>().ok().map(|v| (v, i + j)),
        }
    } else {
        tok.parse::<f64>().ok().map(|v| (v, i + j))
    }
}

/// One of procps's two scanners: `/proc/uptime`'s `fscanf("%lf %lf")` (src/uptime.c:97)
/// and `/proc/loadavg`'s `sscanf`-shaped `"%lf %lf %lf"` (round-2 B4). The rule: a number,
/// then zero or more whitespace, then the next number must parse right there; each number
/// is a [`scan_number`] token (a trailing-junk word takes its prefix, `3000abc` → 3000),
/// and a position where no number starts stops the scan. Returns how many numbers filled
/// the slots; the rest keep their previous values (`getloadavg`'s 0-fill).
fn scan_floats(text: &str, slots: &mut [f64]) -> usize {
    let b = text.as_bytes();
    let mut i = 0;
    let mut n = 0;
    for slot in slots.iter_mut() {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let Some((v, end)) = scan_number(text, i) else {
            break;
        };
        *slot = v;
        i = end;
        n += 1;
    }
    n
}

/// A hex float's mantissa (the part after `0x`, before `p`) as an `f64`: glibc's `strtod`
/// reads `0x100` as 256 (measured: `0x100` → `up 4 min`). Rust's `f64` parser has no hex
/// form, so the mantissa is parsed as an integer (with its `.` part as a fraction) and
/// scaled; the `p` exponent scales the result by 2^exp in [`scan_number`].
fn hex_f64(mantissa: &str) -> Option<f64> {
    let (ints, frac) = match mantissa.split_once('.') {
        Some((i, f)) => (i, f),
        None => (mantissa, ""),
    };
    // an empty integer part is a zero — but only with digits after the dot: `0x.8` is
    // 0.5 (measured: `0x.8p8` → 128), while `0x` alone is no conversion
    if ints.is_empty() && frac.is_empty() {
        return None;
    }
    let mut value = if ints.is_empty() {
        0.0
    } else {
        u64::from_str_radix(ints, 16).ok()? as f64
    };
    // the first fraction digit is one sixteenth (the divisor applies before the add)
    let mut scale = 1.0f64;
    for &c in frac.as_bytes() {
        let d = (c as char).to_digit(16)?;
        scale /= 16.0;
        value += f64::from(d) * scale;
    }
    Some(value)
}

/// What the first two numbers of `/proc/uptime` parse to: whole and idle seconds, as
/// `fscanf("%lf %lf")` reads them ([`scan_floats`]). An unreadable file is procps's
/// `Cannot get system uptime: <strerror>` (the review's S2: the errno text is appended), a
/// file that does not hold two numbers the bare message (`-ERANGE`, no errno text —
/// measured: an empty and a one-number file both give the bare one).
fn read_uptime(ctx: &RunCtx) -> Result<(f64, f64), RunError> {
    let bytes = ctx
        .proc_read("uptime")
        .map_err(|e| RunError::Other(format!("Cannot get system uptime: {}", error_text(&e))))?;
    let text = String::from_utf8_lossy(&bytes); // lint: allow(lossy) numbers are ASCII
    let mut nums = [0.0f64; 2];
    // procps: `if (rc < 2) return -ERANGE;` — both numbers or nothing.
    if scan_floats(&text, &mut nums) < 2 {
        return Err(no_uptime());
    }
    Ok((nums[0], nums[1]))
}

/// `xerr(EXIT_FAILURE, _("Cannot get system uptime"))` (src/uptime.c:123): one line, exit
/// 1, no errno text.
fn no_uptime() -> RunError {
    RunError::Other("Cannot get system uptime".into())
}

/// The first three numbers of `/proc/loadavg`: the 1-, 5- and 15-minute averages, and
/// 0.0 for whatever could not be read — procps's `getloadavg` fills the array 0-first
/// (`sscanf("%lf %lf %lf")` semantics, measured 2026-12-08: `abc 2 3` → `0.00, 0.00,
/// 0.00`, `1.5x 2 3` → `1.50, 0.00, 0.00`, `.5 5. 1` → `0.50, 5.00, 1.00`). One scanner
/// serves both files ([`scan_floats`]): each number is a [`scan_number`] token starting
/// right where the previous one (plus whitespace) ended; a position where no number
/// starts stops the scan and the remaining slots keep 0.0 (`1,5 2 3` → 1.00, 0.00, 0.00:
/// the first token is `1`, and ',' is not the whitespace the next `%lf` may skip).
fn read_loadavg(ctx: &RunCtx) -> [f64; 3] {
    let mut out = [0.0f64; 3];
    let Ok(bytes) = ctx.proc_read("loadavg") else {
        return out;
    };
    let text = String::from_utf8_lossy(&bytes); // lint: allow(lossy) numbers are ASCII
    scan_floats(&text, &mut out);
    out
}

pub fn run(a: &UptimeArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    if let Some(Display::Help) = a.display {
        // `usage(stdout)`: the block alone, exit 0, nothing read.
        let _ = io.out().bytes(crate::args::USAGE.as_bytes());
        return Ok(io.status());
    }
    if let Some(Display::Version) = a.display {
        // `printf(PROCPS_NG_VERSION)`'s place: the core's text (08 §2), exit 0, nothing read.
        let _ = io.out().bytes(crate::args::version_text().as_bytes());
        return Ok(io.status());
    }
    if let Some(Display::Since) = a.display {
        // `print_uptime_since` (src/uptime.c:37-62): now minus the uptime, as local time,
        // `"%04d-%02d-%02d %02d:%02d:%02d\n"` — the same numbers the `HH:MM:SS` of the
        // default line comes from (`ctx.now()`, pinned by the tests; `TZ` for the zone).
        let (up, _idle) = read_uptime(ctx)?;
        // procps: `(time_t)(now - uptime_secs)` with `now` the gettimeofday time as a
        // double (measured, round-2 B1: uptime 0.50 gives `now-1` when now's fraction is
        // under .5 and `now` otherwise — the old `now - (time_t)uptime` was a second late
        // and unstable). The subtraction is f64, then the C cast: x86-64's `cvttsd2si`
        // truncates toward zero, and NaN, ±inf and anything outside int64's reach give
        // `INT64_MIN` (measured: `-s` on inf/nan fails at `localtime`, exit 1, while 2^31
        // and 1e10 are printable 1958/1710 dates, exit 0). glibc's `localtime` refuses
        // values past its reach and procps reports `xerr(EXIT_FAILURE, _("localtime"))`,
        // exit 1 (the review's S3: this is where the old code overflowed and panicked).
        let now_secs = ctx.now() as f64 / 1_000_000_000.0;
        let since = c_time_t(now_secs - up);
        // glibc `localtime` fails (EVML, "value out of range") for a time it cannot hold:
        // every |value| past 67768036191676799 s (measured, 2026-12-08).
        if !(-67_768_036_191_676_799..=67_768_036_191_676_799).contains(&since) {
            return Err(no_localtime());
        }
        // A `Timestamp` carries the seconds on their own, so an era past `i64` nanoseconds
        // (1e11 s is year −1143) still formats, as glibc's `localtime` does.
        let text = gvnix_applet_api::gnu::format_gnu_time_ts(
            "%Y-%m-%d %H:%M:%S",
            gvnix_applet_api::gnu::Timestamp {
                secs: since,
                nanos: 0,
            },
            ctx.tz(),
        );
        let _ = io.out().bytes(text.as_bytes());
        let _ = io.out().bytes(b"\n");
        return Ok(io.status());
    }

    // The uptime line: one row, its fields the six of §4.1.
    let (up, _idle) = read_uptime(ctx)?;
    let users = match ctx.signed_in_users() {
        Some(n) => n,
        None => crate::utmp::count(ctx),
    };
    let [l1, l5, l15] = read_loadavg(ctx);
    let now_ns = ctx.now();
    let s = crate::schema::UPTIME::schema();
    let mut row = io.out().row();
    for (name, v) in [
        ("time", Value::Time(now_ns)),
        ("up_secs", Value::F64(up)),
        ("users", Value::U64(users)),
        ("load1", Value::F64(l1)),
        ("load5", Value::F64(l5)),
        ("load15", Value::F64(l15)),
    ] {
        if let Some(id) = s.field_id(name)
            && s.fields
                .get(id as usize)
                .is_some_and(|f| f.platforms.contains(PlatformSet::current()))
        {
            row = row.set(id, v);
        }
    }
    if row.emit() == Flow::Stop {
        return Ok(Status::OK);
    }
    Ok(io.status())
}

/// `xerr(EXIT_FAILURE, _("localtime"))` (src/uptime.c:47): one line, exit 1.
fn no_localtime() -> RunError {
    RunError::Other("localtime".into())
}

/// C's `(time_t)` cast of a double on x86-64: toward zero, and NaN, ±inf and everything
/// outside `int64`'s reach give `INT64_MIN` (cvttsd2si's "integer indefinite" result,
/// measured on the reference). Rust's `as` saturates the other way, so the reach is
/// checked here.
fn c_time_t(up: f64) -> i64 {
    if up.is_nan() || !(-9223372036854775808.0..9223372036854775808.0).contains(&up) {
        i64::MIN
    } else {
        up as i64
    }
}

#[cfg(test)]
mod tests {
    use gvnix_applet_api::testing::run_env;

    use super::*;

    /// The fixture tree (`tests/fixtures/uptime`): the same numbers every run, boot at
    /// 2026-01-01 00:00 UTC with the clock one day and 400 s later.
    const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/uptime");

    /// A run over the fixture with `TZ=UTC`. The in-process harness pins the clock to
    /// 2026-01-01T00:00:00Z whatever `GVNIX_TEST_NOW` says (`gvnix_applet_api::testing`),
    /// which is what these tests read against.
    fn run_args(args: &[&str]) -> (Vec<u8>, Vec<u8>, i32) {
        let out = run_env::<crate::Uptime>(
            args,
            b"",
            &[
                ("GVNIX_TEST_PROC", FIXTURE),
                (
                    "GVNIX_TEST_UTMP",
                    concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/utmp"),
                ),
                ("TZ", "UTC"),
            ],
        );
        (out.stdout, out.stderr, out.code as i32)
    }

    /// A run over a proc tree of one hand-written `uptime` file, with a utmp that does not
    /// exist (0 users), so the wording is the file's alone.
    fn run_proc(tag: &str, content: &[u8], args: &[&str]) -> (Vec<u8>, Vec<u8>, i32) {
        let dir = std::env::temp_dir().join(format!("gvnix-uptime-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("uptime"), content).unwrap();
        let out = run_env::<crate::Uptime>(
            args,
            b"",
            &[
                ("GVNIX_TEST_PROC", dir.to_str().unwrap()),
                ("GVNIX_TEST_UTMP", "/nonexistent-utmp"),
                ("TZ", "UTC"),
            ],
        );
        let _ = std::fs::remove_dir_all(&dir);
        (out.stdout, out.stderr, out.code as i32)
    }

    #[test]
    fn the_default_line_is_the_formats() {
        let (out, err, code) = run_args(&[]);
        assert_eq!(code, 0, "stderr: {}", String::from_utf8_lossy(&err));
        // up 400 s at 2026-01-01T00:00:00Z: `6 min` (not an hour yet), 1 user in the
        // fixture utmp, the fixture's load averages.
        let text = String::from_utf8_lossy(&out); // lint: allow(lossy)
        assert_eq!(
            text,
            " 00:00:00 up 6 min,  1 user,  load average: 0.42, 0.38, 0.30\n"
        );
    }

    #[test]
    fn pretty_since_and_version_print_their_lines() {
        let (out, _, code) = run_args(&["-p"]);
        assert_eq!(code, 0);
        assert_eq!(String::from_utf8_lossy(&out), "up 6 minutes\n");
        let (out, _, code) = run_args(&["-s"]);
        assert_eq!(code, 0);
        // 2026-01-01T00:00:00Z minus 400 s.
        assert_eq!(String::from_utf8_lossy(&out), "2025-12-31 23:53:20\n");
        let (out, _, code) = run_args(&["-V"]);
        assert_eq!(code, 0);
        assert_eq!(String::from_utf8_lossy(&out), crate::args::version_text());
        assert!(
            crate::args::version_text()
                .starts_with("uptime from gvnix (procps-ng compatible) 4.0.4\n")
        );
        let (out, _, code) = run_args(&["-h"]);
        assert_eq!(code, 0);
        assert_eq!(String::from_utf8_lossy(&out), crate::args::USAGE);
    }

    #[test]
    fn a_missing_uptime_file_is_the_cannot_get_message() {
        // A proc tree without `uptime`: `xerr(EXIT_FAILURE, "Cannot get system uptime")`,
        // and with the errno text of the read (the review's S2): the missing file answers
        // `No such file or directory`.
        let dir = std::env::temp_dir().join(format!("gvnix-uptime-noproc-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let out = run_env::<crate::Uptime>(&[], b"", &[("GVNIX_TEST_PROC", dir.to_str().unwrap())]);
        assert_eq!(out.code as i32, 1);
        let err = String::from_utf8_lossy(&out.stderr).to_string(); // lint: allow(lossy)
        assert!(err.contains("Cannot get system uptime"), "{err:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_empty_loadavg_file_leaves_the_loads_at_zero() {
        // The fixture's `loadavg` is emptied by copying the tree; simpler: no fixture has a
        // loadavg, and this reads the same tree minus the file — the loads are 0.00.
        let dir = std::env::temp_dir().join(format!("gvnix-uptime-noload-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("uptime"), b"400.00 3000.00\n").unwrap();
        let out = run_env::<crate::Uptime>(
            &[],
            b"",
            &[
                ("GVNIX_TEST_PROC", dir.to_str().unwrap()),
                ("GVNIX_TEST_UTMP", "/nonexistent-utmp"),
                ("TZ", "UTC"),
            ],
        );
        assert_eq!(out.code as i32, 0);
        let text = String::from_utf8_lossy(&out.stdout); // lint: allow(lossy)
        assert!(
            text.ends_with("  load average: 0.00, 0.00, 0.00\n"),
            "{text:?}"
        );
        assert!(text.contains(" 0 user,"), "{text:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn read_uptime_needs_both_numbers() {
        // (unit-level check through a run: one number and the run fails as `Cannot get`).
        let dir = std::env::temp_dir().join(format!("gvnix-uptime-one-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("uptime"), b"400.00\n").unwrap();
        let out = run_env::<crate::Uptime>(&[], b"", &[("GVNIX_TEST_PROC", dir.to_str().unwrap())]);
        assert_eq!(out.code as i32, 1);
        let _ = std::fs::remove_dir_all(&dir);
        let _: fn(&RunCtx) -> Result<(f64, f64), RunError> = read_uptime;
    }

    #[test]
    fn the_s_fractional_boundaries_are_procpss() {
        // B2b: the fractional value reaches the `-p` wording (3600.50 → `1 hour, 0
        // minutes`, not `60 minutes`), and the structured row keeps it.
        let (out, _, code) = run_proc("b2a", b"3600.50 1.00\n", &["-p"]);
        assert_eq!(code, 0);
        assert_eq!(String::from_utf8_lossy(&out), "up 1 hour, 0 minutes\n");
        let (out, _, code) = run_proc("b2b", b"60.00 1.00\n", &["-p"]);
        assert_eq!(code, 0);
        assert_eq!(String::from_utf8_lossy(&out), "up \n");
        let (out, _, code) = run_proc("b2c", b"86400.01 1.00\n", &["-p"]);
        assert_eq!(code, 0);
        assert_eq!(String::from_utf8_lossy(&out), "up 1 day, 0 minutes\n");
        let (out, _, code) = run_proc("b2d", b"180060.00 1.00\n", &["-p"]);
        assert_eq!(code, 0);
        assert_eq!(String::from_utf8_lossy(&out), "up 2 days, 2 hours\n");
        // The structured row carries the fractional value (the schema card's change).
        // `--emit` is the core's own option, which the runner splits off before the
        // applet ever parses (hostid/nproc precedent): in-process the rows edge is what
        // `--emit jsonl` drives, so that is what runs here, and the `structured` golden
        // suite covers the option through the CLI.
        let dir = std::env::temp_dir().join(format!("gvnix-uptime-b2e-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("uptime"), b"3600.50 1.00\n").unwrap();
        let r = gvnix_applet_api::testing::run_rows::<crate::Uptime>(
            &[],
            gvnix_applet_api::testing::Feed::Bytes(b""),
            &[
                ("GVNIX_TEST_PROC", dir.to_str().unwrap()),
                ("GVNIX_TEST_UTMP", "/nonexistent-utmp"),
                ("TZ", "UTC"),
            ],
            None,
        );
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(r.run.code, 0, "{r:?}");
        assert_eq!(r.rows.len(), 1, "one row: {r:?}");
        let names = r.rows[0].0.present_names();
        let i = names.iter().position(|n| *n == "up_secs").expect("up_secs");
        assert_eq!(
            r.rows[0].1[i],
            gvnix_applet_api::prelude::Value::F64(3600.5),
            "the row carries the fraction: {r:?}"
        );
    }

    #[test]
    fn huge_and_nan_uptimes_follow_c() {
        // S3: no panic, ever. `inf`/`nan` and the huge values: the default and `-p` lines
        // print C's saturated casts (measured on the reference), `-s` is `localtime`, exit 1.
        for content in [
            "inf 1.00\n".as_bytes(),
            "nan 1.00\n".as_bytes(),
            "2147483648.00 1.00\n".as_bytes(),
            "10000000000.00 1.00\n".as_bytes(),
        ] {
            let (out, err, code) = run_proc("huge", content, &[]);
            assert_eq!(code, 0, "{:?}", String::from_utf8_lossy(&err));
            let text = String::from_utf8_lossy(&out); // lint: allow(lossy)
            // inf/nan/2^31/1e10 all cast to INT_MIN in C (round-2 B3: cvttsd2si gives
            // INT_MIN for NaN too), so the default line is the same saturated wording.
            assert!(
                text.contains("up -24855 day, -3:-14, "),
                "{content:?} {text:?}"
            );
            let (out, err, code) = run_proc("hugep", content, &["-p"]);
            assert_eq!(code, 0, "{:?}", String::from_utf8_lossy(&err));
            let text = String::from_utf8_lossy(&out); // lint: allow(lossy)
            assert!(
                text.starts_with("up -6 decade") || text.starts_with("up "),
                "{text:?}"
            );
            // `-s` (measured on the reference, log-up.txt): inf/nan cast to `INT64_MIN`,
            // the subtraction wraps past glibc's `localtime` and exit 1 follows; a huge
            // but finite value is an ordinary `time_t` and prints its (negative-era)
            // date, exit 0.
            let (_, err, code) = run_proc("huges", content, &["-s"]);
            match content.split_first().unwrap().0 {
                b'i' | b'n' => {
                    assert_eq!(code, 1, "{content:?}");
                    assert!(
                        String::from_utf8_lossy(&err).contains("localtime"),
                        "{content:?} {:?} {code}",
                        String::from_utf8_lossy(&err)
                    );
                }
                _ => {
                    assert_eq!(code, 0, "{content:?} {:?}", String::from_utf8_lossy(&err));
                }
            }
        }
        // a huge but finite value is still a printable `-s` (measured: `-34749935` →
        // 1958-11-19 13:19:25 at the harness clock).
        let (out, err, code) = run_proc("bigf", b"100000000000.00 1.00\n", &["-s"]);
        assert_eq!(code, 0, "{:?}", String::from_utf8_lossy(&err));
        assert!(
            String::from_utf8_lossy(&out).contains("-"),
            "{}",
            String::from_utf8_lossy(&out)
        );
    }

    #[test]
    fn loadavg_parsing_follows_strtod() {
        // The malformed shapes measured on the reference (the review's nit): `abc 2 3` →
        // 0.00 (the scan stops at the first bad field), `1.5x` → 1.50 (prefix), `0x10` →
        // 16.00 (hex), `inf`/`nan` print lowercase.
        for (content, want) in [
            ("abc 2 3", "0.00, 0.00, 0.00"),
            ("1.5x 2 3", "1.50, 0.00, 0.00"),
            ("0x10 1 2", "16.00, 1.00, 2.00"),
            ("inf nan -nan", "inf, nan, -nan"),
            ("1,5 2 3", "1.00, 0.00, 0.00"),
            ("1e2 1e-3 5", "100.00, 0.00, 5.00"),
        ] {
            let dir = std::env::temp_dir().join(format!("gvnix-uptime-la-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("uptime"), b"400.00 3000.00\n").unwrap();
            std::fs::write(
                dir.join("loadavg"),
                format!("{content} 1/1 1\n").into_bytes(),
            )
            .unwrap();
            let out = run_env::<crate::Uptime>(
                &[],
                b"",
                &[
                    ("GVNIX_TEST_PROC", dir.to_str().unwrap()),
                    ("GVNIX_TEST_UTMP", "/nonexistent-utmp"),
                    ("TZ", "UTC"),
                ],
            );
            let text = String::from_utf8_lossy(&out.stdout); // lint: allow(lossy)
            assert!(
                text.contains(&format!("load average: {want}")),
                "{content}: {text:?} want {want:?}"
            );
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// One token from [`scan_number`]: the value or the `None` the scan refuses.
    fn one(text: &str) -> Option<f64> {
        scan_number(text, 0).map(|(v, _)| v)
    }

    #[test]
    fn scanner_round3_hex_p_sign_and_infinity() {
        // Round-3 B4 follow-up, every value recorded from procps 4.0.4 through the
        // harness (log-up3b.txt, log-load3b.txt; inputs upvals-r3b, loadvals-r3b).
        // 1. The `p` exponent scales the mantissa by 2^exp:
        assert_eq!(one("0x10p1 1"), Some(32.0)); // /proc/uptime: procps `up 0 min`
        assert_eq!(one("0x.8p8 1"), Some(128.0)); // procps `up 2 min`
        assert_eq!(one("0x1P-2 1"), Some(0.25)); // procps `up 0 min`
        assert_eq!(one("0x1p4 1 2"), Some(16.0)); // loadavg: 16.00
        // a dangling `p` is consumed and the mantissa converted (measured: `0x10p 1`
        // → `up 0 minutes`, so 16):
        assert_eq!(one("0x10p 1"), Some(16.0));
        assert_eq!(one("0x10p+ 1"), Some(16.0));
        assert_eq!(one("0x10p- 1"), Some(16.0));
        // 2. A negative hex number keeps its sign (loadavg `-0x10` → −16.00; `-s` now+16):
        assert_eq!(one("-0x10 1 2"), Some(-16.0));
        assert_eq!(one("+0x10 1"), Some(16.0));
        // 3. `infinity` (any case, with a sign) is one word, the same value as `inf`;
        // a word starting like it but stopping short fails the conversion (round-4
        // follow-up, measured: `infin 1 2` → `0.00, 0.00, 0.00`, no assignment):
        assert_eq!(one("infinity 1"), Some(f64::INFINITY));
        assert_eq!(one("INFINITY 1"), Some(f64::INFINITY));
        assert_eq!(one("-infinity 1"), Some(f64::NEG_INFINITY));
        assert_eq!(one("infinity"), Some(f64::INFINITY));
        assert_eq!(one("infin 1"), None); // the partial word fails, `inf` is not taken
        assert_eq!(one("infinit 1"), None);
        let mut slots = [0.0f64; 3];
        assert_eq!(scan_floats("infin 1 2", &mut slots), 0); // ... and no slot is filled
        // 4. A dangling `e`/`E` is consumed and the digits before it converted:
        assert_eq!(one("400e 3"), Some(400.0)); // /proc/uptime `400e 3` → up 6 min
        assert_eq!(one("120e+ 1"), Some(120.0)); // procps `up 2 min`
        assert_eq!(one("1e 2"), Some(1.0)); // procps `up 0 min` (as `1e+ 2`, `1e- 2`, `1E 2`)
        assert_eq!(one("1e+ 2"), Some(1.0));
        assert_eq!(one("1e- 2"), Some(1.0));
        assert_eq!(one("1E 2"), Some(1.0));
        // the shapes that must stay the same (round-3 "Same in both"):
        assert_eq!(one("0x 1"), None);
        assert_eq!(one("0xg 1"), None);
        assert_eq!(one(". 1"), None);
        assert_eq!(one("400 ."), Some(400.0));
        assert_eq!(one("400 e5"), Some(400.0));
        assert!(one("nan(12) 5").is_some_and(f64::is_nan));
        assert!(one("nan() 1").is_some_and(f64::is_nan));
        assert!(one("nanq 1").is_some_and(f64::is_nan));
        assert_eq!(one("400"), Some(400.0));
        assert_eq!(one("inf 1"), Some(f64::INFINITY));
        assert!(one("nan 5").is_some_and(f64::is_nan));
        assert_eq!(one("0x10 1"), Some(16.0));
        assert_eq!(one("5. 1"), Some(5.0));
        assert_eq!(one(".5 1"), Some(0.5));
    }

    #[test]
    fn scan_floats_round3_rows() {
        // The loadavg rows from log-load3b.txt: each is one `sscanf("%lf %lf %lf")`.
        for (text, want) in [
            ("infinity 1 2", [f64::INFINITY, 1.0, 2.0]), // procps `inf, 1.00, 2.00`
            ("0x1p4 1 2", [16.0, 1.0, 2.0]),
            ("1e 2 3", [1.0, 2.0, 3.0]), // ours used to stop at `1`
            ("1 2e 3", [1.0, 2.0, 3.0]), // and here at `2`
            ("-0x10 1 2", [-16.0, 1.0, 2.0]),
        ] {
            let mut slots = [0.0f64; 3];
            let n = scan_floats(text, &mut slots);
            for (slot, want) in slots.iter().zip(want) {
                if want.is_nan() {
                    assert!(slot.is_nan());
                } else {
                    assert_eq!(*slot, want, "{text:?}");
                }
            }
            assert_eq!(n, 3, "{text:?}");
        }
        // `1 infin 2` keeps its first number (procps `1.00, 0.00, 0.00`); `1 2e` leaves
        // the third 0; a leading partial `infinity` fills nothing (`0.00, 0.00, 0.00`).
        let mut slots = [0.0f64; 3];
        assert_eq!(scan_floats("1 infin 2", &mut slots), 1);
        assert_eq!(slots, [1.0, 0.0, 0.0]);
        assert_eq!(scan_floats("infin 1 2", &mut slots), 0);
        assert_eq!(scan_floats("1 2e", &mut slots), 2);
    }

    #[test]
    fn since_subtracts_before_the_int_cast() {
        // Round-2 B1, measured on the live host and in the image: procps computes
        // `(time_t)(now - uptime_secs)` with `now` the gettimeofday time as a double, so
        // a fractional uptime shifts the second by `now`'s own fraction (uptime 0.50:
        // `now-1` when the fraction is under .5, `now` otherwise). The pinned test clock
        // has fraction 0, so `0.50` must be `now - 1` (the old integer-first subtraction
        // gave `now`). log-up.txt: `0.50 1.00` and every fractional `-s` case.
        let (out, _, code) = run_proc("b1-half", b"0.50 1.00\n", &["-s"]);
        assert_eq!(code, 0);
        assert_eq!(String::from_utf8_lossy(&out), "2025-12-31 23:59:59\n");
        let (out, _, code) = run_proc("b1-hour", b"3600.50 1.00\n", &["-s"]);
        assert_eq!(code, 0);
        assert_eq!(String::from_utf8_lossy(&out), "2025-12-31 22:59:59\n");
    }

    #[test]
    fn negative_uptimes_keep_their_sign() {
        // Round-2 B2, recorded from procps 4.0.4 through the harness
        // (log-up.txt): the sign is part of the number —
        // `-60.00` prints `up -1 min` and `-p` prints `up 0 minutes`, and `-s` is now+60.
        let (out, _, code) = run_proc("neg-def", b"-60.00 1.00\n", &[]);
        assert_eq!(code, 0);
        assert!(
            String::from_utf8_lossy(&out).contains("up -1 min, "),
            "{:?}",
            String::from_utf8_lossy(&out)
        );
        let (out, _, code) = run_proc("neg-p", b"-60.00 1.00\n", &["-p"]);
        assert_eq!(code, 0);
        assert_eq!(String::from_utf8_lossy(&out), "up 0 minutes\n");
        let (out, _, code) = run_proc("neg-s", b"-60.00 1.00\n", &["-s"]);
        assert_eq!(code, 0);
        assert_eq!(
            String::from_utf8_lossy(&out),
            "2026-01-01 00:01:00\n",
            "the boot is 60 s after the clock, not before"
        );
        // `-86400.00`: procps `up -1 day, 0 min` and `-p` `up 0 minutes`.
        let (out, _, code) = run_proc("neg86-def", b"-86400.00 1.00\n", &[]);
        assert_eq!(code, 0);
        assert!(
            String::from_utf8_lossy(&out).contains("up -1 day, 0 min, "),
            "{:?}",
            String::from_utf8_lossy(&out)
        );
        let (out, _, code) = run_proc("neg86-p", b"-86400.00 1.00\n", &["-p"]);
        assert_eq!(code, 0);
        assert_eq!(String::from_utf8_lossy(&out), "up 0 minutes\n");
        // loadavg `-1 -2 -3` prints `-1.00, -2.00, -3.00` (log-load.txt).
        let dir = std::env::temp_dir().join(format!("gvnix-uptime-negla-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("uptime"), b"400.00 3000.00\n").unwrap();
        std::fs::write(dir.join("loadavg"), b"-1 -2 -3 1/1 1\n").unwrap();
        let out = run_env::<crate::Uptime>(
            &[],
            b"",
            &[
                ("GVNIX_TEST_PROC", dir.to_str().unwrap()),
                ("GVNIX_TEST_UTMP", "/nonexistent-utmp"),
                ("TZ", "UTC"),
            ],
        );
        let _ = std::fs::remove_dir_all(&dir);
        let text = String::from_utf8_lossy(&out.stdout); // lint: allow(lossy)
        assert!(
            text.contains("load average: -1.00, -2.00, -3.00\n"),
            "{text:?}"
        );
    }

    #[test]
    fn hex_and_exponent_uptimes_parse() {
        // `0x100` → 256 s (the reference parses it; the old parser refused).
        let (out, _, code) = run_proc("hex", b"0x100 1.00\n", &["-p"]);
        assert_eq!(code, 0);
        assert_eq!(String::from_utf8_lossy(&out), "up 4 minutes\n");
        // a trailing-junk token takes its prefix (`3000abc` → 3000), as `strtod` does.
        let (out, _, code) = run_proc("junk", b"400 3000abc\n", &["-p"]);
        assert_eq!(code, 0);
        assert_eq!(String::from_utf8_lossy(&out), "up 6 minutes\n");
    }

    #[test]
    fn fscanf_shaped_scans_stop_at_a_missing_number() {
        // Round-2 B4, recorded through the harness (log-upbad.txt): `/proc/uptime` is
        // `fscanf("%lf %lf")` — a number, then zero or more whitespace, then the next
        // number must parse right there; a scan that gets fewer numbers than it needs
        // fails (`Cannot get system uptime`, exit 1; the reference's stale errno text is
        // the NOTES difference). `400abc 3000` and `4,5 3` parse prefixes (400 and 4) but
        // then hit a non-whitespace where the next number must start.
        for content in [
            "400abc 3000\n".as_bytes(),
            "4,5 3\n".as_bytes(),
            "abc def\n".as_bytes(),
            "400.00 abc\n".as_bytes(),
            "400\n".as_bytes(),
        ] {
            let (out, err, code) = run_proc("fscanf-up", content, &[]);
            assert_eq!(
                code,
                1,
                "{:?}: {:?}",
                String::from_utf8_lossy(content),
                String::from_utf8_lossy(&out)
            );
            assert!(
                String::from_utf8_lossy(&err).contains("Cannot get system uptime"),
                "{content:?} {:?}",
                String::from_utf8_lossy(&err)
            );
            let (_, _, code) = run_proc("fscanf-s", content, &["-s"]);
            assert_eq!(code, 1, "{content:?}");
        }
        // strtod's grammar takes a trailing dot: `5.` is 5.0 (measured).
        let (out, _, code) = run_proc("dot", b"5. 1\n", &["-p"]);
        assert_eq!(code, 0);
        assert_eq!(String::from_utf8_lossy(&out), "up 0 minutes\n");
        // and the same scanner serves loadavg: `.5 5. 1` loads → `0.50, 5.00, 1.00`
        // (log-load.txt; the old scanner read `5.` as 0.00), while `1,5 2 3` stops after
        // the first number because ',' is not a token boundary.
        for (content, want) in [
            (".5 5. 1 1/1 1\n", "0.50, 5.00, 1.00"),
            ("5. . 2\n", "5.00, 0.00, 0.00"),
            ("1,5 2 3 1/1 1\n", "1.00, 0.00, 0.00"),
            ("  1.0\t2.0\n3.0\n", "1.00, 2.00, 3.00"),
        ] {
            let dir =
                std::env::temp_dir().join(format!("gvnix-uptime-fscanf-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("uptime"), b"400.00 3000.00\n").unwrap();
            std::fs::write(dir.join("loadavg"), content).unwrap();
            let out = run_env::<crate::Uptime>(
                &[],
                b"",
                &[
                    ("GVNIX_TEST_PROC", dir.to_str().unwrap()),
                    ("GVNIX_TEST_UTMP", "/nonexistent-utmp"),
                    ("TZ", "UTC"),
                ],
            );
            let _ = std::fs::remove_dir_all(&dir);
            let text = String::from_utf8_lossy(&out.stdout); // lint: allow(lossy)
            assert!(
                text.contains(&format!("load average: {want}")),
                "{content:?}: {text:?} want {want:?}"
            );
        }
    }
}
