//! Timestamps written as text, for comparisons with `Time` fields (`mtime > '2026-01-01'`)
//! and `CAST`: `YYYY-MM-DD[( |T)HH:MM[:SS[.fraction]]][Z|±HH[:MM]]`. Without an offset
//! the time is UTC (gvnix reads no time zone database for SQL; tests pin `TZ=UTC`).

/// Days since 1970-01-01 of a proleptic Gregorian date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (i64::from(m) + 9) % 12;
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// `(year, month, day)` of a day count since 1970-01-01.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn days_in_month(y: i64, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        _ => 28,
    }
}

struct Cur<'a> {
    b: &'a [u8],
    i: usize,
}

impl Cur<'_> {
    fn digits(&mut self, n: usize) -> Option<u32> {
        let s = self.b.get(self.i..self.i + n)?;
        if !s.iter().all(u8::is_ascii_digit) {
            return None;
        }
        self.i += n;
        Some(s.iter().fold(0, |a, d| a * 10 + u32::from(d - b'0')))
    }

    fn eat(&mut self, c: u8) -> bool {
        if self.b.get(self.i) == Some(&c) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn done(&self) -> bool {
        self.i == self.b.len()
    }
}

/// Parses a timestamp; nanoseconds since the Unix epoch.
pub fn parse(s: &str) -> Option<i64> {
    let mut c = Cur {
        b: s.trim().as_bytes(),
        i: 0,
    };
    let y = i64::from(c.digits(4)?);
    if !c.eat(b'-') {
        return None;
    }
    let mo = c.digits(2)?;
    if !c.eat(b'-') {
        return None;
    }
    let d = c.digits(2)?;
    if !(1..=12).contains(&mo) || d == 0 || d > days_in_month(y, mo) {
        return None;
    }
    let (mut h, mut mi, mut sec, mut frac) = (0u32, 0u32, 0u32, 0i64);
    if c.eat(b' ') || c.eat(b'T') || c.eat(b't') {
        h = c.digits(2)?;
        if !c.eat(b':') {
            return None;
        }
        mi = c.digits(2)?;
        if c.eat(b':') {
            sec = c.digits(2)?;
            if c.eat(b'.') || c.eat(b',') {
                let start = c.i;
                let mut scale = 100_000_000i64;
                while let Some(dg) = c.digits(1) {
                    frac += i64::from(dg) * scale;
                    scale /= 10;
                }
                if c.i == start {
                    return None;
                }
            }
        }
        if h > 23 || mi > 59 || sec > 60 {
            return None;
        }
    }
    let mut offset = 0i64;
    if c.eat(b'Z') || c.eat(b'z') {
    } else if c.b.get(c.i).is_some_and(|x| *x == b'+' || *x == b'-') {
        let neg = c.b[c.i] == b'-';
        c.i += 1;
        let oh = i64::from(c.digits(2)?);
        let om = if c.eat(b':') {
            i64::from(c.digits(2)?)
        } else {
            i64::from(c.digits(2).unwrap_or(0))
        };
        offset = (oh * 3600 + om * 60) * if neg { -1 } else { 1 };
    }
    if !c.done() {
        return None;
    }
    let secs = days_from_civil(y, mo, d) * 86_400
        + i64::from(h) * 3600
        + i64::from(mi) * 60
        + i64::from(sec)
        - offset;
    secs.checked_mul(1_000_000_000)?.checked_add(frac)
}

/// `YYYY-MM-DD HH:MM:SS[.fffffffff]` (UTC) for a time value (`CAST(t AS TEXT)`).
pub fn format(ns: i64) -> String {
    let secs = ns.div_euclid(1_000_000_000);
    let frac = ns.rem_euclid(1_000_000_000);
    let (y, m, d) = civil_from_days(secs.div_euclid(86_400));
    let t = secs.rem_euclid(86_400);
    let base = format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}",
        t / 3600,
        t / 60 % 60,
        t % 60
    );
    if frac == 0 {
        base
    } else {
        format!("{base}.{frac:09}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: i64 = 1_000_000_000;

    #[test]
    fn dates_and_times() {
        assert_eq!(parse("1970-01-01"), Some(0));
        assert_eq!(parse("2026-01-01"), Some(1_767_225_600 * S));
        assert_eq!(parse("2026-01-01 00:00:01"), Some((1_767_225_600 + 1) * S));
        assert_eq!(
            parse("2026-01-01T12:30"),
            Some((1_767_225_600 + 45_000) * S)
        );
        assert_eq!(parse("1969-12-31 23:59:59"), Some(-S));
        assert_eq!(parse("2024-02-29"), Some(1_709_164_800 * S));
        assert_eq!(
            parse("2026-01-01 00:00:00.5"),
            Some(1_767_225_600 * S + S / 2)
        );
        assert_eq!(parse(" 2026-01-01Z "), Some(1_767_225_600 * S));
    }

    #[test]
    fn offsets() {
        assert_eq!(parse("2026-01-01T01:00:00+01:00"), parse("2026-01-01"));
        assert_eq!(parse("2026-01-01T00:00:00-0130"), parse("2026-01-01T01:30"));
        assert_eq!(parse("2026-01-01T00:00:00+05"), parse("2025-12-31T19:00"));
    }

    #[test]
    fn rejects() {
        for bad in [
            "",
            "2026",
            "2026-1-01",
            "2026-13-01",
            "2025-02-29",
            "2026-01-32",
            "2026-01-01 24:00",
            "2026-01-01 12",
            "2026-01-01x",
            "2026-01-01 00:00:00.",
            "abc",
        ] {
            assert_eq!(parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn format_round_trips() {
        for s in [
            "1970-01-01 00:00:00",
            "2026-11-11 10:02:19",
            "1969-07-20 20:17:40",
            "2000-02-29 23:59:59.000000001",
        ] {
            assert_eq!(format(parse(s).unwrap()), s);
        }
    }
}
