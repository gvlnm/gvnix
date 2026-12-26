// Derived from procps-ng 4.0.4 library/uptime.c, Copyright (C) the procps-ng authors,
// GPL-2.0-or-later (docs/08 §2).
//!
//! The uptime line: procps's `procps_uptime_sprint` (default) and
//! `procps_uptime_sprint_short` (`-p`), library/uptime.c:118-163 and 172-263.
//!
//! Default: `" %02d:%02d:%02d up "` (the leading space is procps's, not the core's), then
//! `"%d %s, "` days when there are any (`day`/`days`), then the hours as `"%2d:%02d, "` —
//! two-wide hours, so ` 1:00` — or `"%d min, "` when the hours are 0, then `"%2d "` users
//! (two-wide, so ` 0` and `10`) with `users > 1 ? "users" : "user"`, and finally
//! `",  load average: %.2f, %.2f, %.2f"` (two spaces after the comma).
//!
//! `-p`: `"up "` and then the non-zero units, decades down to hours, each `"%d %s"` with
//! `> 1 ? plural : singular` per unit and `", "` between them. The minute term appears
//! only when there are minutes to count — strictly over a minute (`left > 0` after the
//! units, the same strict threshold as the units above). So `60.00` is `up ` (nothing),
//! `3660` is `up 1 hour`, `86460.00` is `up 1 day`, and `3600.50` is
//! `up 1 hour, 0 minutes` (measured against the reference image, 2026-12-08; the review's
//! B2a).
//!
//! Both compute their units from the double with **strict `>` thresholds** and leave out
//! zero units, on the fractional value: `3600.50` is `up 1 hour, 0 minutes` and `86400.01`
//! is `up 1 day, 0 minutes` (the review's B2b), so the row carries the fractional seconds
//! (`run.rs`) and every comparison and division here is on that double.
//!
//! Values outside `int`'s reach print what C's own casts give: the huge cases fall to
//! `INT_MIN` (`up -24855 day, -3:-14` and the matching `-p` string, both measured on the
//! reference), because a C `(int)` cast of an out-of-range double is implementation-defined
//! and x86-64's `cvttsd2si` gives `INT_MIN` — for NaN too, so `nan 5` prints the same
//! saturated line while `-p` (every comparison false) stays `up ` (round-2 B3, measured).
//! The cast is exact up to `2147483647.99…`: `2147483647.00` is INT_MAX, `up 24855 days,
//!  3:14`.

use std::io;

use gvnix_applet_api::prelude::*;

/// A second, a minute, an hour, a day, a week, a year, a decade — procps's own constants.
const MIN: i64 = 60;
const HOUR: i64 = 60 * MIN;
const DAY: i64 = 24 * HOUR;
const WEEK: i64 = 7 * DAY;
const YEAR: i64 = 365 * DAY;
const DECADE: i64 = 10 * YEAR;

/// What C's `(int)` cast of an out-of-range double gives on x86-64 (measured, round-2 B3:
/// truncation is exact up to `2147483647.99…`, and `cvttsd2si`'s "integer indefinite" —
/// NaN, ±inf and anything past that reach — is `INT_MIN`): the constants `long()` divides,
/// so `up -24855 day, -3:-14`.
const SAT: i64 = i32::MIN as i64;

/// The row's `up_secs` as procps sees it: the fractional value in hundredths of a second
/// (B2b), C's `(int)` cast of the seconds first — `INT_MIN` outside `int`'s reach and for
/// NaN, exact up to `2147483647.99…` — and the hundredths dropped by that truncation.
fn seconds(up: f64) -> i64 {
    c_int(up)
}

/// C's `(int)` cast of a double on x86-64 (`cvttsd2si`): the value truncates toward zero
/// and is exact up to `2147483647.99…`; NaN, ±inf and anything past `int`'s reach give
/// `INT_MIN` (measured: `2147483648` and `1e10` → `-2147483648`; `nan` → `-2147483648`,
/// round-2 B3b). Used for every count procps computes from a double.
fn c_int(up: f64) -> i64 {
    // saturate only where the truncated value leaves `int`'s reach: from 2147483648.0
    // up and down to −2147483649.0 (−2147483648.5 truncates back into range).
    if up.is_nan() || up >= 2147483648.0 || up <= -2147483649.0 {
        SAT
    } else {
        up.trunc() as i64
    }
}

/// One load average as glibc's `printf("%.2f")` prints it: `nan`/`-nan` for NaN by its
/// sign bit (Rust would print `NaN`), everything else Rust's own `{:.2}` (which already
/// agrees with glibc on `inf`/`-inf` and the decimals; measured on the reference).
fn c_float(x: f64) -> String {
    if x.is_nan() {
        return if x.is_sign_negative() { "-nan" } else { "nan" }.to_string();
    }
    format!("{x:.2}")
}

/// The default line's fields: `pretty` picks the two wordings, `tz` the zone of the
/// `HH:MM:SS` (`TZ`, as `ls`; procps asks its libc `localtime` for the same).
pub struct UpText {
    pub pretty: bool,
    pub tz: gvnix_applet_api::gnu::Tz,
}

impl TextFormatter for UpText {
    fn shown_fields(&self) -> Vec<&str> {
        if self.pretty {
            return Vec::new();
        }
        vec!["load1", "load5", "load15"]
    }

    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        let up = r
            .get_named("up_secs")
            .and_then(|v| match v {
                Value::U64(n) => Some(*n as f64),
                Value::F64(n) => Some(*n),
                _ => None,
            })
            .unwrap_or(0.0);
        let mut out = Vec::new();
        if self.pretty {
            out.extend_from_slice(b"up ");
            out.extend_from_slice(pretty(up).as_bytes());
            out.push(b'\n');
        } else {
            // `" %02d:%02d:%02d up "` — the leading space is procps's (library/uptime.c:141).
            out.push(b' ');
            if let Some(Value::Time(ns)) = r.get_named("time") {
                out.extend_from_slice(format_gnu_time("%H:%M:%S", *ns, self.tz).as_bytes());
            }
            out.extend_from_slice(b" up ");
            out.extend_from_slice(long(up).as_bytes());
            let users = r
                .get_named("users")
                .and_then(|v| match v {
                    Value::U64(n) => Some(*n),
                    _ => None,
                })
                .unwrap_or(0);
            // `"%2d "` users, then `"%s,  load average: ..."` (library/uptime.c:151-159).
            out.extend_from_slice(format!("{users:2} ",).as_bytes());
            out.extend_from_slice(if users > 1 { b"users" } else { b"user" });
            let f = |name: &str| {
                r.get_named(name)
                    .and_then(|v| match v {
                        Value::F64(n) => Some(*n),
                        _ => None,
                    })
                    .unwrap_or(0.0)
            };
            // glibc's `%.2f` wordings, measured on the reference (review nit, log-load.txt):
            // `inf`/`-inf` lowercase, and NaN as `nan`/`-nan` by its sign bit — Rust's
            // `{:.2}` prints `NaN`, so NaN goes through [`c_float`].
            // Windows has no load average: the line ends at the users.
            if matches!(r.get_named("load1"), Some(Value::F64(_))) {
                out.extend_from_slice(
                    format!(
                        ",  load average: {}, {}, {}",
                        c_float(f("load1")),
                        c_float(f("load5")),
                        c_float(f("load15"))
                    )
                    .as_bytes(),
                );
            }
            out.push(b'\n');
        }
        w.write_all(&out)
    }
}

/// The `-p` wording, mirroring `procps_uptime_sprint_short` exactly (library/uptime.c:171-267,
/// read 2026-12-08; measured 2026-12-08). `up` is the fractional seconds of
/// `/proc/uptime` (the row's `up_secs`, B2b). The C computes
///
/// ```c
/// if (uptime_secs>UNIT) { n = (int)uptime_secs / UNIT; uptime_secs -= n*UNIT; }
/// else n = 0;
/// ```
///
/// for decade, year, week, day, hour, minute in turn, then prints every unit whose `n`
/// is non-zero, comma-separated, and the minute term under
/// `if (upminutes || (!upminutes && uptime_secs < 60))` — so a leftover under a minute
/// prints `0 minutes` when nothing bigger printed.
pub fn pretty(up: f64) -> String {
    let mut left = up;
    let mut terms: Vec<(i64, &str)> = Vec::new();
    for (unit, name) in [
        (DECADE as f64, "decade"),
        (YEAR as f64, "year"),
        (WEEK as f64, "week"),
        (DAY as f64, "day"),
        (HOUR as f64, "hour"),
    ] {
        // `if (uptime_secs>UNIT) { n = (int)uptime_secs / UNIT; uptime_secs -= n*UNIT; }
        // else n = 0;` — a value that is exactly a unit does not fill its own place.
        if left > unit {
            let n = c_int(left) / unit as i64;
            terms.push((n, name));
            left -= (n as f64) * unit;
        }
    }
    let mut s = String::new();
    for (n, name) in terms.iter().copied() {
        if !s.is_empty() {
            s.push_str(", ");
        }
        let plural = if n > 1 { "s" } else { "" };
        s.push_str(&format!("{n} {name}{plural}"));
    }
    // the minute, as C computes it: `if (s>60) { upminutes = (int)s/60; s -= upminutes*60; }`
    // — the threshold is strict, so an exact minute leaves 60.0 and upminutes 0. Then the
    // clause `if (upminutes || (!upminutes && s < 60))`.
    let mut upminutes = 0;
    if left > MIN as f64 {
        upminutes = c_int(left) / MIN;
        left -= (upminutes as f64) * MIN as f64;
    }
    if upminutes != 0 || left < MIN as f64 {
        if !s.is_empty() {
            s.push_str(", ");
        }
        let plural = if upminutes != 1 { "s" } else { "" };
        s.push_str(&format!("{upminutes} minute{plural}"));
    }
    s
}

/// The default line's uptime part, mirroring `procps_uptime_sprint` (library/uptime.c:117-160,
/// read 2026-12-08): `days` from the truncated seconds over a day, `hours` and `minutes`
/// from the truncated seconds modulo, and the ` %2d:%02d` vs `%d min` choice on `hours`.
pub fn long(up: f64) -> String {
    let secs = seconds(up);
    let days = secs / DAY;
    let hours = (secs / HOUR) % 24;
    let minutes = (secs / MIN) % 60;
    let mut s = String::new();
    if days != 0 {
        let plural = if days > 1 { "s" } else { "" };
        s.push_str(&format!("{days} day{plural}, "));
    }
    if hours != 0 {
        s.push_str(&format!("{hours:2}:{minutes:02}, "));
    } else {
        s.push_str(&format!("{minutes} min, "));
    }
    s
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_wording_is_procpss() {
        // every row measured in the reference image, 2026-12-08 (job 265, B2b).
        assert_eq!(long(0.0), "0 min, ");
        assert_eq!(long(59.0), "0 min, ");
        assert_eq!(long(90.0), "1 min, ");
        assert_eq!(long(3540.0), "59 min, ");
        assert_eq!(long(3600.0), " 1:00, "); // the hours take over from `min` here
        assert_eq!(long(3661.0), " 1:01, "); // two-wide hours
        assert_eq!(long(86400.0), "1 day, 0 min, "); // the hours of a day are 0: `0 min`
        assert_eq!(long(86401.0), "1 day, 0 min, ");
        assert_eq!(long(100000.0), "1 day,  3:46, ");
        assert_eq!(long(180060.0), "2 days,  2:01, ");
        assert_eq!(long(604860.0), "7 days, 1 min, ");
        assert_eq!(long(31536000.0), "365 days, 0 min, ");
        assert_eq!(long(315360000.0), "3650 days, 0 min, ");
        // out of `int`'s reach: C's cast saturates (measured on the reference). The cast
        // is exact up to 2147483647.99…, so `2147483647.00` is INT_MAX, not saturated
        // (round-2 B3a, log-up.txt: procps `up 24855 days,  3:14`).
        assert_eq!(long(2147483647.0), "24855 days,  3:14, ");
        assert_eq!(long(2147483647.99), "24855 days,  3:14, ");
        assert_eq!(long(2147483648.0), "-24855 day, -3:-14, ");
        assert_eq!(long(1e10), "-24855 day, -3:-14, ");
        // nan: x86-64's cvttsd2si gives INT_MIN for NaN too (round-2 B3b, measured:
        // procps's default line for `nan 5` is `up -24855 day, -3:-14`).
        assert_eq!(long(f64::NAN), "-24855 day, -3:-14, ");
    }

    #[test]
    fn the_pretty_wording_is_procpss() {
        // every row from the C source, re-derived 2026-12-08 (job 265, B2a/B2b): the
        // algorithm is library/uptime.c:182-266 (strict `>` thresholds, `left %= unit`
        // with the exact multiples, the minute clause `upminutes || (!upminutes && s<60)`).
        assert_eq!(pretty(0.0), "0 minutes"); // nothing bigger, leftover under 60
        assert_eq!(pretty(30.0), "0 minutes");
        assert_eq!(pretty(59.0), "0 minutes");
        assert_eq!(pretty(59.99), "0 minutes");
        assert_eq!(pretty(60.0), ""); // leftover == 60: no minute threshold, clause false
        assert_eq!(pretty(61.0), "1 minute");
        assert_eq!(pretty(119.0), "1 minute");
        assert_eq!(pretty(120.0), "2 minutes");
        assert_eq!(pretty(3540.0), "59 minutes");
        assert_eq!(pretty(3599.0), "59 minutes");
        assert_eq!(pretty(3600.0), "60 minutes"); // exactly an hour: not > an hour
        assert_eq!(pretty(3600.5), "1 hour, 0 minutes"); // the leftover second < 60
        assert_eq!(pretty(3601.0), "1 hour, 0 minutes");
        assert_eq!(pretty(3660.0), "1 hour"); // 60 s of minutes: nothing to print (B2a)
        assert_eq!(pretty(3660.5), "1 hour, 1 minute");
        assert_eq!(pretty(7200.0), "2 hours, 0 minutes"); // not > 2 hours? 7200 == 2 hours
        assert_eq!(pretty(7260.0), "2 hours"); // B2a: leftover 60 s prints nothing
        assert_eq!(pretty(86400.0), "24 hours, 0 minutes"); // not > a day
        assert_eq!(pretty(86400.01), "1 day, 0 minutes"); // B2b
        assert_eq!(pretty(86401.0), "1 day, 0 minutes");
        assert_eq!(pretty(86460.0), "1 day"); // B2a
        assert_eq!(pretty(100000.0), "1 day, 3 hours, 46 minutes");
        assert_eq!(pretty(180060.0), "2 days, 2 hours"); // B2a
        assert_eq!(pretty(200000.0), "2 days, 7 hours, 33 minutes");
        assert_eq!(pretty(604800.0), "7 days, 0 minutes"); // exactly a week: not > a week
        assert_eq!(pretty(604860.0), "1 week"); // B2a
        assert_eq!(pretty(31536000.0), "52 weeks, 24 hours, 0 minutes"); // not > a year
        assert_eq!(pretty(31536000.5), "1 year, 0 minutes"); // B2b
        assert_eq!(pretty(31536001.0), "1 year, 0 minutes");
        assert_eq!(pretty(63072000.0), "2 years, 0 minutes"); // exactly two years
        assert_eq!(pretty(63072001.0), "2 years, 0 minutes");
        assert_eq!(pretty(315360000.0), "10 years, 0 minutes"); // not > a decade
        assert_eq!(pretty(315360000.5), "1 decade, 0 minutes");
        // out of `int`'s reach: the double thresholds are crossed by negatives and the
        // C casts print (measured on the reference, reproduced by the same algorithm).
        assert_eq!(
            pretty(2147483648.0),
            "-6 decade, -68 year, -3550 week, -24855 day, -596523 hour, -35791394 minutes"
        );
        assert_eq!(pretty(1e10), pretty(2147483648.0));
        // `2147483647.00` is INT_MAX, not saturated (round-2 B3a, measured: procps
        // `-p` gives `up 6 decades, 8 years, 5 weeks, 3 hours, 14 minutes`).
        assert_eq!(
            pretty(2147483647.0),
            "6 decades, 8 years, 5 weeks, 3 hours, 14 minutes"
        );
        // nan: every comparison with NaN is false, so `-p` stays empty (B3b, measured).
        assert_eq!(pretty(f64::NAN), "");
    }

    #[test]
    fn seconds_follows_c_casts() {
        assert_eq!(seconds(0.0), 0);
        assert_eq!(seconds(3600.50), 3600);
        assert_eq!(seconds(-1.0), -1); // a C cast truncates toward zero
        // NaN: cvttsd2si's "integer indefinite" is INT_MIN (round-2 B3b).
        assert_eq!(seconds(f64::NAN), SAT);
        assert_eq!(seconds(f64::INFINITY), SAT);
        assert_eq!(seconds(1e300), SAT);
        assert_eq!(seconds(2147483646.0), 2147483646);
        // exact up to 2147483647.99… (round-2 B3a), saturated only from 2147483648.0
        assert_eq!(seconds(2147483647.0), 2147483647);
        assert_eq!(seconds(2147483647.99), 2147483647);
        assert_eq!(seconds(2147483648.0), SAT);
        assert_eq!(seconds(4294967296.0), SAT);
        assert_eq!(seconds(-2147483647.0), -2147483647);
        assert_eq!(seconds(-2147483648.0), -2147483648); // INT_MIN itself is in range
        assert_eq!(seconds(-2147483648.5), -2147483648); // truncates back into range
        assert_eq!(seconds(-2147483649.0), SAT);
        assert_eq!(seconds(-4294967296.0), SAT);
    }
}
