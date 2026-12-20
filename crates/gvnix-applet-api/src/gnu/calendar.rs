//! Proleptic Gregorian calendar arithmetic on `i64` (shared by `date` parsing and formatting).
//!
//! Algorithms: Howard Hinnant, "chrono-Compatible Low-Level Date Algorithms" (public domain).

use super::tz::Tz;

/// Days since 1970-01-01 for a civil date; `m` is 1..=12, `d` may be any value (it is simply
/// added, which gives `mktime`-style normalisation of out-of-range days).
pub(crate) fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    // Normalise the month first so that callers can pass e.g. m = 14.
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

/// Civil date `(year, month 1..=12, day 1..=31)` for days since 1970-01-01.
pub(crate) fn civil_from_days(z: i64) -> (i64, u32, u32) {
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

pub(crate) fn is_leap(y: i64) -> bool {
    y.rem_euclid(4) == 0 && (y.rem_euclid(100) != 0 || y.rem_euclid(400) == 0)
}

pub(crate) fn days_in_month(y: i64, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if is_leap(y) => 29,
        _ => 28,
    }
}

/// A broken-down local time (`struct tm` with a full-width year).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Tm {
    pub year: i64,
    /// 1..=12
    pub mon: u32,
    pub mday: u32,
    pub hour: u32,
    pub min: u32,
    pub sec: u32,
    /// 0 = Sunday
    pub wday: u32,
    /// 0-based day of the year
    pub yday: u32,
    pub nsec: u32,
}

/// Breaks `secs` (since the epoch, UTC) down in `tz` (its offset at that instant).
pub(crate) fn breakdown(secs: i64, nsec: u32, tz: &Tz) -> Tm {
    let local = i128::from(secs) + i128::from(tz.offset_at(secs));
    let days = local.div_euclid(86_400);
    let sod = local.rem_euclid(86_400) as u32;
    // |days| < 2^64 / 86400, so this fits in i64.
    let days = days as i64;
    let (year, mon, mday) = civil_from_days(days);
    let yday = (days - days_from_civil(year, 1, 1)) as u32;
    Tm {
        year,
        mon,
        mday,
        hour: sod / 3600,
        min: sod / 60 % 60,
        sec: sod % 60,
        wday: (days + 4).rem_euclid(7) as u32,
        yday,
        nsec,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        for z in [
            -1_000_000, -719_468, -1, 0, 1, 365, 10_957, 20_455, 2_932_896,
        ] {
            let (y, m, d) = civil_from_days(z);
            assert_eq!(days_from_civil(y, i64::from(m), i64::from(d)), z);
        }
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
        assert_eq!(days_from_civil(2026, 1, 2), 20_455);
        assert_eq!(days_from_civil(1, 1, 1), -719_162);
        // normalisation: 2026-02-31 → 2026-03-03, month 13 → next January
        assert_eq!(days_from_civil(2026, 2, 31), days_from_civil(2026, 3, 3));
        assert_eq!(days_from_civil(2026, 13, 1), days_from_civil(2027, 1, 1));
        assert_eq!(days_from_civil(2026, 0, 1), days_from_civil(2025, 12, 1));
    }

    #[test]
    fn leap_and_lengths() {
        assert!(is_leap(2000) && is_leap(2024) && !is_leap(1900) && !is_leap(2026));
        assert!(is_leap(0) && is_leap(-4) && !is_leap(-1));
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2026, 2), 28);
        assert_eq!(days_in_month(2026, 4), 30);
    }

    #[test]
    fn breakdown_fields() {
        let t = breakdown(1_767_323_045, 5, &Tz::utc());
        assert_eq!(
            (
                t.year, t.mon, t.mday, t.hour, t.min, t.sec, t.wday, t.yday, t.nsec
            ),
            (2026, 1, 2, 3, 4, 5, 5, 1, 5)
        );
        let t = breakdown(-1, 0, &Tz::utc());
        assert_eq!(
            (t.year, t.mon, t.mday, t.hour, t.wday, t.yday),
            (1969, 12, 31, 23, 3, 364)
        );
        let t = breakdown(0, 0, &Tz::fixed(-3 * 3600));
        assert_eq!((t.year, t.mday, t.hour), (1969, 31, 21));
        let t = breakdown(i64::MAX, 0, &Tz::fixed(86_400));
        assert!(t.year > 292_000_000_000);
    }
}
