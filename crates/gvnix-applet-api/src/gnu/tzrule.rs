//! POSIX `TZ` strings (`EST5EDT,M3.2.0,M11.1.0`), parsed and evaluated as glibc 2.39's
//! `time/tzset.c` does it, quirks included: the parse keeps whatever a failed rule had already
//! stored, rules for years up to 1970 are computed from 1970-01-01, and a DST name without rules
//! takes its dates from the `posixrules` file (see [`super::tzfile::default_rules`]).

use super::calendar::is_leap;

/// glibc's `enum { J0, J1, M }`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum RuleKind {
    /// `n`: zero-based day of the year, leap days counted.
    #[default]
    J0,
    /// `Jn`: one-based day of the year, February 29 never counted.
    J1,
    /// `Mm.n.d`: day `d` of week `n` of month `m`.
    M,
}

/// One change rule (`tz_rule` without the cached `change`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Rule {
    pub kind: RuleKind,
    pub m: u16,
    pub n: u16,
    pub d: u16,
    /// Time of day of the change, local time before it.
    pub secs: i64,
}

/// A parsed `TZ` string: `[0]` is standard time (its rule is the start of DST), `[1]` daylight
/// time (its rule is the end of DST).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Posix {
    pub names: [String; 2],
    /// Seconds east of UTC.
    pub offsets: [i32; 2],
    pub rules: [Rule; 2],
}

/// What `__tzset_parse_tz` leaves behind.
pub(crate) enum Parsed {
    /// No DST part: one offset and name for all times.
    Fixed(i32, String),
    /// A DST part (possibly malformed, evaluated as glibc evaluates it).
    Rules(Posix),
    /// A DST name with no rules: glibc's `__tzfile_default`, which needs the `posixrules`
    /// file. The caller tries it and falls back to the US rules in the `Posix`.
    Default(Posix),
}

const SECSPERDAY: i64 = 86_400;

/// `__tzset_parse_tz`.
pub(crate) fn parse(tz: &[u8]) -> Parsed {
    let mut p = Posix {
        names: [String::new(), String::new()],
        offsets: [0, 0],
        rules: [Rule::default(); 2],
    };
    let mut i = 0;
    if !(parse_tzname(tz, &mut i, &mut p.names[0]) && parse_offset(tz, &mut i, 0, &mut p.offsets)) {
        return Parsed::Fixed(p.offsets[0], p.names[0].clone());
    }
    if i == tz.len() {
        return Parsed::Fixed(p.offsets[0], p.names[0].clone());
    }
    let mut wants_default = false;
    if parse_tzname(tz, &mut i, &mut p.names[1]) {
        parse_offset(tz, &mut i, 1, &mut p.offsets);
        let rest = &tz[i..];
        wants_default = rest.is_empty() || rest == b",";
    }
    if parse_rule(tz, &mut i, &mut p.rules[0], 0) {
        parse_rule(tz, &mut i, &mut p.rules[1], 1);
    }
    if wants_default {
        Parsed::Default(p)
    } else {
        Parsed::Rules(p)
    }
}

fn parse_tzname(tz: &[u8], pos: &mut usize, out: &mut String) -> bool {
    let start = *pos;
    let mut p = start;
    while tz.get(p).is_some_and(u8::is_ascii_alphabetic) {
        p += 1;
    }
    let (from, len) = if p - start < 3 {
        let mut q = start;
        if tz.get(q) != Some(&b'<') {
            return false;
        }
        q += 1;
        let from = q;
        while tz
            .get(q)
            .is_some_and(|&c| c.is_ascii_alphanumeric() || c == b'+' || c == b'-')
        {
            q += 1;
        }
        let len = q - from;
        if tz.get(q) != Some(&b'>') || len < 3 {
            return false;
        }
        p = q + 1;
        (from, len)
    } else {
        (start, p - start)
    };
    *out = String::from_utf8_lossy(&tz[from..from + len]).into_owned();
    *pos = p;
    true
}

fn compute_offset(ss: u16, mm: u16, hh: u16) -> i32 {
    i32::from(ss.min(59)) + i32::from(mm.min(59)) * 60 + i32::from(hh.min(24)) * 3600
}

fn parse_offset(tz: &[u8], pos: &mut usize, which: usize, offsets: &mut [i32; 2]) -> bool {
    let mut i = *pos;
    if which == 0
        && !tz
            .get(i)
            .is_some_and(|&c| c == b'+' || c == b'-' || c.is_ascii_digit())
    {
        return false;
    }
    let sign = match tz.get(i) {
        Some(b'-') => {
            i += 1;
            1
        }
        Some(b'+') => {
            i += 1;
            -1
        }
        _ => -1,
    };
    *pos = i;
    let (vals, consumed) = scan_hms(tz, i);
    if let Some(hh) = vals[0] {
        offsets[which] = sign * compute_offset(vals[2].unwrap_or(0), vals[1].unwrap_or(0), hh);
    } else if which == 0 {
        offsets[0] = 0;
        return false;
    } else {
        offsets[1] = offsets[0] + 3600;
    }
    *pos = i + consumed;
    true
}

fn parse_rule(tz: &[u8], pos: &mut usize, r: &mut Rule, which: usize) -> bool {
    let mut i = *pos;
    if tz.get(i) == Some(&b',') {
        i += 1;
    }
    match tz.get(i).copied() {
        Some(c) if c == b'J' || c.is_ascii_digit() => {
            r.kind = if c == b'J' {
                RuleKind::J1
            } else {
                RuleKind::J0
            };
            if r.kind == RuleKind::J1 {
                i += 1;
                if !tz.get(i).is_some_and(u8::is_ascii_digit) {
                    return false;
                }
            }
            let (d, end) = strtoul(tz, i);
            if end == i || d > 365 {
                return false;
            }
            if r.kind == RuleKind::J1 && d == 0 {
                return false;
            }
            r.d = d as u16;
            i = end;
        }
        Some(b'M') => {
            r.kind = RuleKind::M;
            // sscanf (tz, "M%hu.%hu.%hu%n", ...): each value is stored as it is read.
            let mut j = i + 1;
            let mut got = 0;
            for k in 0..3 {
                if k > 0 {
                    if tz.get(j) != Some(&b'.') {
                        break;
                    }
                    j += 1;
                }
                let Some((v, end)) = scan_hu(tz, j) else {
                    break;
                };
                match k {
                    0 => r.m = v,
                    1 => r.n = v,
                    _ => r.d = v,
                }
                got += 1;
                j = end;
            }
            if got != 3 || r.m < 1 || r.m > 12 || r.n < 1 || r.n > 5 || r.d > 6 {
                return false;
            }
            i = j;
        }
        None => {
            r.kind = RuleKind::M;
            (r.m, r.n, r.d) = if which == 0 { (3, 2, 0) } else { (11, 1, 0) };
        }
        Some(_) => return false,
    }
    match tz.get(i) {
        None | Some(b',') => r.secs = 2 * 3600,
        Some(b'/') => {
            i += 1;
            if i == tz.len() {
                return false;
            }
            let negative = tz[i] == b'-';
            i += usize::from(negative);
            let (vals, consumed) = scan_hms(tz, i);
            i += consumed;
            let hh = i64::from(vals[0].unwrap_or(2));
            let mm = i64::from(vals[1].unwrap_or(0));
            let ss = i64::from(vals[2].unwrap_or(0));
            r.secs = (if negative { -1 } else { 1 }) * (hh * 3600 + mm * 60 + ss);
        }
        Some(_) => return false,
    }
    *pos = i;
    true
}

/// `sscanf (s, "%hu%n:%hu%n:%hu%n", ...)`: the values read (stored one by one) and the bytes
/// consumed by the last successful `%n`.
fn scan_hms(s: &[u8], from: usize) -> ([Option<u16>; 3], usize) {
    let mut vals = [None; 3];
    let mut j = from;
    let mut consumed = 0;
    for (k, slot) in vals.iter_mut().enumerate() {
        if k > 0 {
            if s.get(j) != Some(&b':') {
                break;
            }
            j += 1;
        }
        let Some((v, end)) = scan_hu(s, j) else {
            break;
        };
        *slot = Some(v);
        j = end;
        consumed = j - from;
    }
    (vals, consumed)
}

fn is_c_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

/// scanf's `%hu`: optional white space and sign, then digits (`strtoul`, truncated to 16 bits).
fn scan_hu(s: &[u8], from: usize) -> Option<(u16, usize)> {
    let mut j = from;
    while s.get(j).copied().is_some_and(is_c_space) {
        j += 1;
    }
    let negative = match s.get(j) {
        Some(b'-') => {
            j += 1;
            true
        }
        Some(b'+') => {
            j += 1;
            false
        }
        _ => false,
    };
    let (v, end) = strtoul(s, j);
    if end == j {
        return None;
    }
    let v = if negative { v.wrapping_neg() } else { v };
    Some((v as u16, end))
}

/// `strtoul (s, &end, 10)` from a digit: the value (saturating at `ULONG_MAX`) and the end.
fn strtoul(s: &[u8], from: usize) -> (u64, usize) {
    let mut j = from;
    let mut v: u64 = 0;
    let mut overflow = false;
    while let Some(&c) = s.get(j).filter(|c| c.is_ascii_digit()) {
        match v
            .checked_mul(10)
            .and_then(|v| v.checked_add(u64::from(c - b'0')))
        {
            Some(n) => v = n,
            None => overflow = true,
        }
        j += 1;
    }
    (if overflow { u64::MAX } else { v }, j)
}

/// glibc's `__mon_yday`, read as one flat array: a month index past either row reads the next
/// row (or 0 beyond both), which is what a malformed stored rule (`M13.1.0`) makes glibc do.
fn mon_yday(leap: bool, idx: i64) -> i64 {
    const T: [i64; 26] = [
        0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334, 365, //
        0, 31, 60, 91, 121, 152, 182, 213, 244, 274, 305, 335, 366,
    ];
    let flat = if leap { 13 } else { 0 } + idx;
    usize::try_from(flat)
        .ok()
        .and_then(|i| T.get(i))
        .copied()
        .unwrap_or(0)
}

/// `compute_change`: when the change of `rule` (whose zone is `offset` east of UTC) happens in
/// `year`.
fn compute_change(rule: &Rule, offset: i32, year: i64) -> i64 {
    let mut t = if year > 1970 {
        ((year - 1970) * 365 + ((year - 1) / 4 - 1970 / 4) - ((year - 1) / 100 - 1970 / 100)
            + ((year - 1) / 400 - 1970 / 400))
            .saturating_mul(SECSPERDAY)
    } else {
        0
    };
    let d = i64::from(rule.d);
    match rule.kind {
        RuleKind::J1 => {
            t += (d - 1) * SECSPERDAY;
            if d >= 60 && is_leap(year) {
                t += SECSPERDAY;
            }
        }
        RuleKind::J0 => t += d * SECSPERDAY,
        RuleKind::M => {
            let leap = is_leap(year);
            let m = i64::from(rule.m);
            let before = mon_yday(leap, m - 1);
            let len = mon_yday(leap, m) - before;
            t += before * SECSPERDAY;
            // Zeller's congruence, in C's truncating arithmetic.
            let m1 = (m + 9) % 12 + 1;
            let yy0 = if m <= 2 { year - 1 } else { year };
            let yy1 = yy0 / 100;
            let yy2 = yy0 % 100;
            let mut dow = ((26 * m1 - 2) / 10 + 1 + yy2 + yy2 / 4 + yy1 / 4 - 2 * yy1) % 7;
            if dow < 0 {
                dow += 7;
            }
            let mut day = d - dow;
            if day < 0 {
                day += 7;
            }
            for _ in 1..rule.n {
                if day + 7 >= len {
                    break;
                }
                day += 7;
            }
            t += day * SECSPERDAY;
        }
    }
    t - i64::from(offset) + rule.secs
}

impl Posix {
    /// `__tz_compute` for the instant `t`, whose UTC year is `year`: `(is DST, index into
    /// names/offsets)`.
    pub(crate) fn is_dst(&self, t: i64, year: i64) -> bool {
        let c0 = compute_change(&self.rules[0], self.offsets[0], year);
        let c1 = compute_change(&self.rules[1], self.offsets[1], year);
        if c0 > c1 {
            t < c1 || t >= c0
        } else {
            t >= c0 && t < c1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(s: &str) -> Posix {
        match parse(s.as_bytes()) {
            Parsed::Rules(p) | Parsed::Default(p) => p,
            Parsed::Fixed(..) => panic!("{s:?}: no DST part"),
        }
    }

    #[test]
    fn fixed_forms() {
        let fixed = |s: &str| match parse(s.as_bytes()) {
            Parsed::Fixed(o, n) => (o, n),
            _ => panic!("{s:?}"),
        };
        assert_eq!(fixed("UTC0"), (0, "UTC".into()));
        assert_eq!(fixed("EST5"), (-18_000, "EST".into()));
        assert_eq!(fixed("<+0530>-5:30"), (19_800, "+0530".into()));
        assert_eq!(fixed("Foo"), (0, "Foo".into()));
        assert_eq!(fixed("Asia/Kolkata"), (0, "Asia".into()));
        assert_eq!(fixed("AB"), (0, String::new()));
        assert_eq!(fixed("UTC+25"), (-86_400, "UTC".into()));
        assert_eq!(fixed("UTC+99:99"), (-(24 * 3600 + 59 * 60), "UTC".into()));
        assert_eq!(fixed("ABCDEFGHIJKLMNOPQRS-1").1.len(), 19);
    }

    #[test]
    fn rule_forms() {
        let p = rules("EST5EDT,M3.2.0,M11.1.0");
        assert_eq!(p.offsets, [-18_000, -14_400]);
        assert_eq!(p.names, ["EST".to_owned(), "EDT".to_owned()]);
        assert_eq!((p.rules[0].m, p.rules[0].n, p.rules[0].secs), (3, 2, 7200));
        assert!(matches!(parse(b"EST5EDT"), Parsed::Default(_)));
        assert!(matches!(parse(b"FOO3BAR,"), Parsed::Default(_)));
        // `UTC5:30:` has a DST part that is only `:` → name "", offset 0, zeroed rules.
        let p = rules("UTC5:30:");
        assert_eq!((p.offsets, p.names[1].as_str()), ([-19_800, 0], ""));
        // A failed `M` rule keeps what sscanf stored.
        let p = rules("FOO3BAR,M13.1.0,M11.1.0");
        assert_eq!((p.rules[0].kind, p.rules[0].m), (RuleKind::M, 13));
        assert_eq!(p.rules[1], Rule::default());
        let p = rules("WART4WARST,J1/0,J365/25");
        assert_eq!((p.rules[0].secs, p.rules[1].secs), (0, 25 * 3600));
    }

    // `TZ=X date -d @T +%Z` (glibc 2.39), see the probes in docs/04 §Tz.
    #[test]
    fn dst_decisions() {
        let at = |s: &str, t: i64| {
            let p = rules(s);
            let year = super::super::calendar::civil_from_days(t.div_euclid(86_400)).0;
            p.is_dst(t, year)
        };
        assert!(at("EST5EDT,M3.2.0,M11.1.0", 1_783_000_000));
        assert!(!at("EST5EDT,M3.2.0,M11.1.0", 1_767_000_000));
        assert!(!at("NZST-12NZDT,M9.5.0,M4.1.0/3", 1_783_000_000));
        assert!(at("NZST-12NZDT,M9.5.0,M4.1.0/3", 1_767_000_000));
        assert!(at("XYZ3ABC2,60/1,300/-1", 1_783_000_000));
        assert!(at("UTC5:30:", 1_783_000_000));
        assert!(!at("FOO3BAR,M13.1.0,M11.1.0", 1_783_000_000));
        assert!(!at("FOO3BAR,J0,J365", 1_783_000_000));
        assert!(at("FOO3BAR,0,365", 1_783_000_000));
        assert!(at("WART4WARST,J1/0,J365/25", 1_783_000_000));
        assert!(!at("WART4WARST,J1/0,J365/25", 1_767_225_600));
    }
}
