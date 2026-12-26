//! Time zones, read from `TZ`, `TZDIR` and `/etc/localtime` as glibc 2.39 reads them.
//!
//! * `TZ` unset: the zone file `/etc/localtime` (UTC if it is missing); on Windows the
//!   system's own setting.
//! * `TZ=""`: the zone file `Universal`; failing that, UTC named `Universal`.
//! * Otherwise (a leading `:` dropped): a zone file, the value taken as a path (absolute, or
//!   under `TZDIR`, default `/usr/share/zoneinfo`); failing that, a POSIX `TZ` string
//!   (`EST5EDT,M3.2.0,M11.1.0`, `<+0530>-5:30`), with glibc's fallbacks: a DST name without
//!   rules borrows the `posixrules` file's dates (or the US rules), and a value that is not a
//!   valid string is UTC named after its leading letters (`Asia/Nowhere` → `Asia`).
//!
//! Each distinct zone is loaded once per process and kept, so [`Tz`] is a small `Copy` value.
//! Not applied: leap seconds (`right/` zones).

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

use super::calendar::{breakdown, civil_from_days, days_from_civil};
use super::tzfile::{self, TZDEFAULT, ZoneFile};
use super::tzrule::{self, Parsed, Posix};

const ABBR_MAX: usize = 15;
/// glibc accepts offsets up to 24 hours in a POSIX `TZ` string.
const MAX_OFFSET: i32 = 24 * 3600;

/// A time zone: a fixed offset, or a zone whose offset and abbreviation change over time.
///
/// Ask it about an instant with [`Tz::offset_at`], [`Tz::is_dst_at`] or [`Tz::at`]; turn a local
/// date and time into an instant with [`Tz::local_to_utc`] (exact) or [`Tz::mktime`] (glibc's
/// `mktime`, which also answers for times in a DST gap). The formatting and parsing helpers of
/// this module ([`super::format_gnu_time_ts`], [`super::parse_gnu_date_ts`]) do this themselves.
#[derive(Clone, Copy)]
pub struct Tz {
    repr: Repr,
    /// `TZDIR` as it was when the zone was read (for `TZ="…"` inside a `date -d` string).
    dir: Option<&'static [u8]>,
}

#[derive(Clone, Copy)]
enum Repr {
    Fixed { offset: i32, abbr: &'static str },
    Zone(&'static Zone),
}

enum Zone {
    Fixed(i32, String),
    Posix(Posix),
    /// A zone file and its footer string's zone (for times after the last transition).
    File(ZoneFile, Option<Box<Zone>>),
}

/// A local date and time (`struct tm` without the derived fields). Fields out of range are
/// normalised by [`Tz::mktime`] as `mktime` normalises them (month 13 is January of the next
/// year, day 0 the last day of the previous month).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CivilTime {
    pub year: i64,
    /// 1 = January.
    pub month: i64,
    pub day: i64,
    pub hour: i64,
    pub minute: i64,
    pub second: i64,
}

impl CivilTime {
    /// Seconds since 1970-01-01 00:00:00 of this wall-clock time, read as if it were UTC.
    fn local_secs(&self) -> Option<i64> {
        let days = days_from_civil(self.year, self.month, self.day);
        days.checked_mul(86_400)?
            .checked_add(self.hour.checked_mul(3600)?)?
            .checked_add(self.minute.checked_mul(60)?)?
            .checked_add(self.second)
    }
}

impl Tz {
    /// UTC, abbreviated `UTC` (what `TZ=UTC date +%Z` prints).
    pub fn utc() -> Tz {
        Tz::named(0, "UTC")
    }

    /// A zone `secs` seconds *east* of UTC (`+19800` = India). The offset is clamped to
    /// ±24 hours. The abbreviation is `UTC` for 0 and otherwise numeric in the tzdata style
    /// (`+0530`, `-03`, `+053015`), like `TZ='<+0530>-5:30'`.
    pub fn fixed(secs: i32) -> Tz {
        let secs = secs.clamp(-MAX_OFFSET, MAX_OFFSET);
        if secs == 0 {
            return Tz::utc();
        }
        let sign = if secs < 0 { '-' } else { '+' };
        let a = secs.unsigned_abs();
        let (h, m, s) = (a / 3600, a / 60 % 60, a % 60);
        let abbr = if s != 0 {
            format!("{sign}{h:02}{m:02}{s:02}")
        } else if m != 0 {
            format!("{sign}{h:02}{m:02}")
        } else {
            format!("{sign}{h:02}")
        };
        Tz::named(secs, &abbr)
    }

    /// A fixed zone with this zone's current offset ([`Tz::offset_secs`]) and the abbreviation
    /// `abbr`. `None` if it is longer than 15 bytes.
    pub fn with_abbreviation(self, abbr: &str) -> Option<Tz> {
        (abbr.len() <= ABBR_MAX).then(|| Tz {
            dir: self.dir,
            ..Tz::named(self.offset_secs(), abbr)
        })
    }

    /// The fixed-offset subset of `TZ` values (the pilot's reading, kept for applets that have
    /// not moved to [`Tz::from_env`] / `ctx.tz()`):
    ///
    /// * `""` → UTC abbreviated `Universal` (glibc's `TZ=` behaviour);
    /// * `UTC`, `GMT`, `Etc/UTC`, `Etc/GMT`, optionally after a leading `:`;
    /// * POSIX `STDoffset` without a DST part: `UTC0`, `EST5`, `UTC-5:30`, `FOO-3:15:20`,
    ///   `<+0530>-5:30`, `<-03>3` (the POSIX sign is inverted: `EST5` is UTC−5).
    ///
    /// Returns `None` for anything else (zoneinfo names like `Asia/Kolkata`, DST rules like
    /// `EST5EDT`, abbreviations shorter than 3 characters, offsets beyond 24 hours). New code
    /// uses [`Tz::from_env`], which reads every value as glibc does.
    pub fn parse(s: &str) -> Option<Tz> {
        if s.is_empty() {
            return Some(Tz::named(0, "Universal"));
        }
        let name = s.strip_prefix(':').unwrap_or(s);
        match name {
            "UTC" | "Etc/UTC" => return Some(Tz::utc()),
            "GMT" | "Etc/GMT" => return Some(Tz::named(0, "GMT")),
            _ => {}
        }
        if name.len() != s.len() {
            // `:file` names a zoneinfo file.
            return None;
        }
        let b = s.as_bytes();
        let (abbr, rest) = if b[0] == b'<' {
            let end = s.find('>')?;
            let inner = &s[1..end];
            if !inner
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'+' || c == b'-')
            {
                return None;
            }
            (inner, &s[end + 1..])
        } else {
            let n = b.iter().take_while(|c| c.is_ascii_alphabetic()).count();
            (&s[..n], &s[n..])
        };
        if abbr.len() < 3 || abbr.len() > ABBR_MAX || rest.is_empty() {
            return None;
        }
        let west = parse_posix_offset(rest)?;
        Some(Tz::named(-west, abbr))
    }

    /// The zone for the variables `TZ` and `TZDIR` (`None` = unset): `/etc/localtime` when `TZ`
    /// is unset. This is what `ctx.tz()` returns.
    pub fn from_env(tz: Option<&OsStr>, tzdir: Option<&OsStr>) -> Tz {
        Tz::from_env_with_default(tz, tzdir, Path::new(TZDEFAULT))
    }

    /// [`Tz::from_env`] with another file for an unset `TZ` (test contexts pass a path that does
    /// not exist, which gives UTC).
    pub fn from_env_with_default(
        tz: Option<&OsStr>,
        tzdir: Option<&OsStr>,
        localtime: &Path,
    ) -> Tz {
        // Windows keeps no such file: the system says the rule
        let rule = if tz.is_none() && localtime == Path::new(TZDEFAULT) {
            gvnix_sys::zone_rule()
        } else {
            None
        };
        Tz::load(
            rule.as_deref()
                .map(str::as_bytes)
                .or(tz.map(OsStr::as_encoded_bytes)),
            tzdir.map(OsStr::as_encoded_bytes),
            localtime,
        )
    }

    /// The zone `TZ=value` would give, with this zone's `TZDIR` (`date -d 'TZ="…" …'`).
    pub(crate) fn reload(&self, value: &[u8]) -> Tz {
        Tz::load(Some(value), self.dir, Path::new(TZDEFAULT))
    }

    fn load(tz: Option<&[u8]>, dir: Option<&[u8]>, localtime: &Path) -> Tz {
        type Key = (Option<Vec<u8>>, Option<Vec<u8>>, Vec<u8>);
        static CACHE: OnceLock<Mutex<HashMap<Key, Tz>>> = OnceLock::new();
        // The localtime file matters only for an unset TZ.
        let key: Key = (
            tz.map(<[u8]>::to_vec),
            dir.map(<[u8]>::to_vec),
            if tz.is_none() {
                localtime.as_os_str().as_encoded_bytes().to_vec()
            } else {
                Vec::new()
            },
        );
        let cache = CACHE.get_or_init(Default::default);
        if let Some(t) = cache.lock().ok().and_then(|c| c.get(&key).copied()) {
            return t;
        }
        let zone = read_zone(tz, dir, localtime);
        let dir = dir.map(|d| &*Box::leak(d.to_vec().into_boxed_slice()));
        let repr = match zone {
            Zone::Fixed(offset, abbr) => Repr::Fixed {
                offset,
                abbr: intern(&abbr),
            },
            z => Repr::Zone(Box::leak(Box::new(z))),
        };
        let t = Tz { repr, dir };
        // The first insert wins: two threads that loaded the same zone at once must both
        // return the cached one, because zones compare by address (`PartialEq`). Overwriting
        // made `RunCtx::tz() == ParseCtx::tz()` fail under parallel tests (staging 36866e0e).
        match cache.lock() {
            Ok(mut c) => *c.entry(key).or_insert(t),
            Err(_) => t,
        }
    }

    /// True for a zone whose offset never changes.
    pub fn is_fixed(&self) -> bool {
        match self.repr {
            Repr::Fixed { .. } => true,
            Repr::Zone(z) => matches!(z, Zone::Fixed(..)),
        }
    }

    /// Seconds east of UTC: for a zone whose offset changes, the offset now (the system clock).
    /// Use [`Tz::offset_at`] for a given instant.
    pub fn offset_secs(&self) -> i32 {
        match self.repr {
            Repr::Fixed { offset, .. } => offset,
            Repr::Zone(_) => self.offset_at(system_now()),
        }
    }

    /// The abbreviation printed by `%Z`: for a zone whose abbreviation changes, the one now.
    /// Use [`Tz::at`] for a given instant.
    pub fn abbreviation(&self) -> &str {
        match self.repr {
            Repr::Fixed { abbr, .. } => abbr,
            Repr::Zone(z) => z.info(system_now()).2,
        }
    }

    /// Seconds east of UTC at the instant `secs` (seconds since the epoch).
    pub fn offset_at(&self, secs: i64) -> i32 {
        self.info(secs).0
    }

    /// Whether daylight saving time is in effect at `secs` (`tm_isdst`).
    pub fn is_dst_at(&self, secs: i64) -> bool {
        self.info(secs).1
    }

    /// The fixed zone in effect at `secs`: its offset and abbreviation (`tm_gmtoff`, `tm_zone`).
    pub fn at(&self, secs: i64) -> Tz {
        match self.repr {
            Repr::Fixed { .. } => *self,
            Repr::Zone(z) => {
                // A loaded zone lives for the process, and so do its names.
                let (offset, _, abbr) = z.info(secs);
                Tz {
                    repr: Repr::Fixed { offset, abbr },
                    dir: self.dir,
                }
            }
        }
    }

    fn info(&self, secs: i64) -> (i32, bool, &'static str) {
        match self.repr {
            Repr::Fixed { offset, abbr } => (offset, false, abbr),
            Repr::Zone(z) => z.info(secs),
        }
    }

    /// glibc's `mktime` in this zone: the instant whose local time is `t`, with `isdst` as
    /// `tm_isdst` (`None` = -1, let the zone decide). For a time that occurs twice, the answer
    /// is the one glibc's search finds first; for a time in a DST gap (which does not occur)
    /// glibc's answer is shifted by the gap, so check the result's fields, or use
    /// [`Tz::local_to_utc`]. `None` on overflow.
    pub fn mktime(&self, req: CivilTime, isdst: Option<bool>) -> Option<i64> {
        // glibc searches with the seconds clamped to 0..=59 and adds the rest back at the end.
        let sec = req.second.clamp(0, 59);
        let adjust = req.second - sec;
        let l_req = CivilTime { second: sec, ..req }.local_secs()?;
        let isdst: i32 = isdst.map_or(-1, i32::from);
        let conv = |t: i64| -> Option<(i64, bool)> {
            let (off, dst, _) = self.info(t);
            Some((t.checked_add(i64::from(off))?, dst))
        };
        // First guess: the offset of the previous call, which is 0 in a fresh glibc process.
        let t0 = l_req;
        let (mut t, mut t1, mut t2) = (t0, t0, t0);
        let mut dst2 = false;
        let mut remaining_probes = 6;
        let mut isd;
        loop {
            let (lt, d) = conv(t)?;
            isd = d;
            let dt = l_req.checked_sub(lt)?;
            if dt == 0 {
                break;
            }
            let oscillating = if isdst < 0 {
                dst2 <= isd
            } else {
                (isdst != 0) != isd
            };
            if t == t1 && t != t2 && oscillating {
                // A spring-forward gap: glibc returns the time the gap's size away.
                return t.checked_add(adjust);
            }
            remaining_probes -= 1;
            if remaining_probes == 0 {
                return None;
            }
            t1 = t2;
            t2 = t;
            t = t.checked_add(dt)?;
            dst2 = isd;
        }
        if isdst >= 0 && (isdst != 0) != isd {
            // The right local time with the wrong tm_isdst: use the offset of the nearest time
            // with the requested one.
            const STRIDE: i64 = 601_200;
            const DELTA_BOUND: i64 = 457_243_209 / 2 + STRIDE;
            let mut delta = STRIDE;
            while delta < DELTA_BOUND {
                for direction in [-1, 1] {
                    let Some(ot) = t.checked_add(delta * direction) else {
                        continue;
                    };
                    let (olt, oisd) = conv(ot)?;
                    if (isdst != 0) == oisd {
                        let gt = ot.checked_add(l_req.checked_sub(olt)?)?;
                        if conv(gt).is_some() {
                            return gt.checked_add(adjust);
                        }
                    }
                }
                delta += STRIDE;
            }
            let dst_difference = i64::from(isdst == 0) - i64::from(!isd);
            return t.checked_add(3600 * dst_difference)?.checked_add(adjust);
        }
        t.checked_add(adjust)
    }

    /// The instant whose local time is exactly `t` (fields in range), with `isdst` as for
    /// [`Tz::mktime`]. `None` for a time that does not occur (a DST gap, a skipped day), for
    /// an `isdst` that is wrong for that time, and for fields out of range: GNU's `mktime_ok`,
    /// which makes `date -d '2026-03-08 02:30'` in New York an invalid date.
    pub fn local_to_utc(&self, t: CivilTime, isdst: Option<bool>) -> Option<i64> {
        let s = self.mktime(t, isdst)?;
        let tm = breakdown(s, 0, &self.at(s));
        let same = tm.year == t.year
            && i64::from(tm.mon) == t.month
            && i64::from(tm.mday) == t.day
            && i64::from(tm.hour) == t.hour
            && i64::from(tm.min) == t.minute
            && i64::from(tm.sec) == t.second;
        same.then_some(s)
    }

    /// The local abbreviations GNU's date parser knows for "now" (`local_time_zone_table`):
    /// the one in effect at `now` and the first with a different `tm_isdst` in the next three
    /// quarters. One name used for both gives `(name, None)`: it does not say which.
    pub(crate) fn local_names(&self, now: i64) -> Vec<(&'static str, Option<bool>)> {
        let (_, d0, n0) = self.info(now);
        let mut v = vec![(n0, Some(d0))];
        for q in 1..=3i64 {
            let Some(p) = now.checked_add(q * 90 * 86_400) else {
                break;
            };
            let (_, d, n) = self.info(p);
            if d != d0 {
                v.push((n, Some(d)));
                break;
            }
        }
        if v.len() == 2 && v[0].0 == v[1].0 {
            v.truncate(1);
            v[0].1 = None;
        }
        v
    }

    fn named(offset_secs: i32, abbr: &str) -> Tz {
        Tz {
            repr: Repr::Fixed {
                offset: offset_secs,
                abbr: intern(abbr),
            },
            dir: None,
        }
    }
}

impl Zone {
    /// `(offset east, tm_isdst, tm_zone)` at the instant `t`.
    fn info(&self, t: i64) -> (i32, bool, &str) {
        match self {
            Zone::Fixed(o, n) => (*o, false, n),
            Zone::Posix(p) => {
                let year = civil_from_days(t.div_euclid(86_400)).0;
                let d = usize::from(p.is_dst(t, year));
                (p.offsets[d], d == 1, &p.names[d])
            }
            Zone::File(f, spec) => {
                let n = f.transitions.len();
                let ty = |i: usize| {
                    let x = &f.types[i];
                    (x.offset, x.isdst, x.abbr.as_str())
                };
                if n == 0 || t < f.transitions[0] {
                    ty(f.types.iter().position(|x| !x.isdst).unwrap_or(0))
                } else if t >= f.transitions[n - 1] {
                    match spec {
                        Some(s) => s.info(t),
                        None => ty(usize::from(f.idxs[n - 1])),
                    }
                } else {
                    let i = f.transitions.partition_point(|&x| x <= t);
                    ty(usize::from(f.idxs[i - 1]))
                }
            }
        }
    }
}

/// glibc's `tzset_internal` + `__tzfile_read` + `__tzset_parse_tz`, and one addition
/// (api-0.120, owner 2026-12-05): on a host with no `/usr/share/zoneinfo` at all (a scratch
/// image) and `TZDIR` unset, a zone name comes from the zones compiled into gvnix. A host
/// that has the directory is read exactly as glibc reads it.
fn read_zone(tz: Option<&[u8]>, dir: Option<&[u8]>, localtime: &Path) -> Zone {
    read_zone_with(tz, dir, localtime, || {
        Path::new(tzfile::DEFAULT_TZDIR).is_dir()
    })
}

fn read_zone_with(
    tz: Option<&[u8]>,
    dir: Option<&[u8]>,
    localtime: &Path,
    have_zoneinfo: impl Fn() -> bool,
) -> Zone {
    let tz = match tz {
        Some(b"") => Some(&b"Universal"[..]),
        t => t,
    };
    let tz = tz.map(|t| t.strip_prefix(b":").unwrap_or(t));
    let file = match tz {
        Some(f) => f,
        None => localtime.as_os_str().as_encoded_bytes(),
    };
    if !file.is_empty()
        && let Some(z) = tzfile::read(&tzfile::resolve(file, dir))
    {
        return file_zone(z, dir);
    }
    if tz.is_some()
        && !file.is_empty()
        && file[0] != b'/'
        && dir.is_none_or(<[u8]>::is_empty)
        && !have_zoneinfo()
        && let Some(z) = tzfile::embedded(file)
    {
        return file_zone(z, dir);
    }
    if tz.is_none() || file.is_empty() || file == TZDEFAULT.as_bytes() {
        return Zone::Fixed(0, "UTC".into());
    }
    posix_zone(file, dir)
}

fn posix_zone(s: &[u8], dir: Option<&[u8]>) -> Zone {
    match tzrule::parse(s) {
        Parsed::Fixed(o, n) => Zone::Fixed(o, n),
        Parsed::Rules(p) => Zone::Posix(p),
        Parsed::Default(p) => {
            match tzfile::default_rules(&p.names[0], &p.names[1], p.offsets[0], p.offsets[1], dir) {
                Some(z) => file_zone(z, dir),
                None => Zone::Posix(p),
            }
        }
    }
}

fn file_zone(z: ZoneFile, dir: Option<&[u8]>) -> Zone {
    let spec = z.spec.as_deref().map(|s| Box::new(posix_zone(s, dir)));
    Zone::File(z, spec)
}

fn intern(s: &str) -> &'static str {
    static NAMES: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let names = NAMES.get_or_init(Default::default);
    let Ok(mut set) = names.lock() else {
        return Box::leak(s.to_owned().into_boxed_str());
    };
    if let Some(&n) = set.get(s) {
        return n;
    }
    let n: &'static str = Box::leak(s.to_owned().into_boxed_str());
    set.insert(n);
    n
}

fn system_now() -> i64 {
    match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_secs()).unwrap_or(i64::MAX),
        Err(e) => -i64::try_from(e.duration().as_secs()).unwrap_or(i64::MAX),
    }
}

impl PartialEq for Tz {
    fn eq(&self, other: &Tz) -> bool {
        let repr = match (self.repr, other.repr) {
            (Repr::Fixed { offset: a, abbr: x }, Repr::Fixed { offset: b, abbr: y }) => {
                a == b && x == y
            }
            (Repr::Zone(a), Repr::Zone(b)) => std::ptr::eq(a, b),
            _ => false,
        };
        repr && self.dir == other.dir
    }
}

impl Eq for Tz {}

impl std::fmt::Debug for Tz {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.repr {
            Repr::Fixed { offset, abbr } => write!(f, "Tz({offset}, {abbr:?})"),
            Repr::Zone(z) => match z {
                Zone::Fixed(o, n) => write!(f, "Tz({o}, {n:?})"),
                Zone::Posix(p) => write!(f, "Tz(posix {:?}/{:?})", p.names[0], p.names[1]),
                Zone::File(..) => write!(f, "Tz(zone file)"),
            },
        }
    }
}

impl Default for Tz {
    fn default() -> Tz {
        Tz::utc()
    }
}

/// `[+-]hh[:mm[:ss]]` → seconds *west* of UTC; the whole string must be consumed.
fn parse_posix_offset(s: &str) -> Option<i32> {
    let (neg, body) = match s.as_bytes()[0] {
        b'-' => (true, &s[1..]),
        b'+' => (false, &s[1..]),
        _ => (false, s),
    };
    let mut parts = body.split(':');
    let mut total: i32 = 0;
    let mut mult = 3600;
    let mut count = 0;
    for part in parts.by_ref() {
        count += 1;
        if count > 3 || part.is_empty() || part.len() > 2 {
            return None;
        }
        if !part.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let v: i32 = part.parse().ok()?;
        if count > 1 && v > 59 {
            return None;
        }
        total += v * mult;
        mult /= 60;
    }
    if total > MAX_OFFSET {
        return None;
    }
    Some(if neg { -total } else { total })
}

#[cfg(test)]
mod tests {
    use super::*;

    // `TZ=X date -d @0 '+%z %Z'` (glibc, GNU date 9.4)
    fn fixtures() -> &'static str {
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../vendor/tzdata/2026f")
    }

    fn zone(name: &str) -> Tz {
        Tz::from_env_with_default(
            Some(OsStr::new(name)),
            Some(OsStr::new(fixtures())),
            Path::new("/nonexistent"),
        )
    }

    fn show(tz: Tz, t: i64) -> String {
        super::super::format_gnu_time_ts(
            "%F %T %z %Z",
            super::super::Timestamp { secs: t, nanos: 0 },
            tz,
        )
    }

    // `TZDIR=vendor/tzdata/2026f TZ=Z date -d @T '+%F %T %z %Z'` (GNU 9.4, glibc 2.39).
    #[test]
    fn glibc_readings() {
        let cases: &[(&str, i64, &str)] = &[
            (
                "Asia/Kolkata",
                1_783_000_000,
                "2026-07-02 19:16:40 +0530 IST",
            ),
            (
                "America/New_York",
                1_783_000_000,
                "2026-07-02 09:46:40 -0400 EDT",
            ),
            (
                "America/New_York",
                1_767_000_000,
                "2025-12-29 04:20:00 -0500 EST",
            ),
            (
                ":America/New_York",
                1_783_000_000,
                "2026-07-02 09:46:40 -0400 EDT",
            ),
            (
                "Asia/Nowhere",
                1_783_000_000,
                "2026-07-02 13:46:40 +0000 Asia",
            ),
            ("AB", 1_783_000_000, "2026-07-02 13:46:40 +0000 "),
            ("Foo", 1_783_000_000, "2026-07-02 13:46:40 +0000 Foo"),
            ("EST5EDT", 1_783_000_000, "2026-07-02 09:46:40 -0400 EDT"),
            ("CET-1CEST", 1_783_000_000, "2026-07-02 15:46:40 +0200 CEST"),
            ("CET-1CEST", 1_773_500_000, "2026-03-14 16:53:20 +0200 CEST"),
            ("CET-1CEST", 3_000_000_000, "2065-01-24 00:20:00 -0500 EST"),
            ("<+05>-5", 1_783_000_000, "2026-07-02 18:46:40 +0500 +05"),
            ("", 1_783_000_000, "2026-07-02 13:46:40 +0000 Universal"),
            (":", 1_783_000_000, "2026-07-02 13:46:40 +0000 UTC"),
            ("/", 1_783_000_000, "2026-07-02 13:46:40 +0000 "),
            ("Etc/GMT+5", 1_783_000_000, "2026-07-02 08:46:40 -0500 -05"),
            ("UTC+25", 1_783_000_000, "2026-07-01 13:46:40 -2400 UTC"),
            ("UTC5:30:", 1_783_000_000, "2026-07-02 13:46:40 +0000 "),
            (
                "FOO3BAR,M13.1.0,M11.1.0",
                1_783_000_000,
                "2026-07-02 10:46:40 -0300 FOO",
            ),
            (
                "XYZ3ABC,J60,J300",
                1_767_000_000,
                "2025-12-29 06:20:00 -0300 XYZ",
            ),
            (
                "NZST-12NZDT,M9.5.0,M4.1.0/3",
                1_767_000_000,
                "2025-12-29 22:20:00 +1300 NZDT",
            ),
            (
                "IST-1GMT0,M10.5.0,M3.5.0/1",
                1_783_000_000,
                "2026-07-02 14:46:40 +0100 IST",
            ),
            (
                "Europe/Moscow",
                -2_208_988_800,
                "1900-01-01 02:30:17 +0230 MMT",
            ),
            (
                "America/Sao_Paulo",
                -2_208_988_800,
                "1899-12-31 20:53:32 -0306 LMT",
            ),
            (
                "Europe/Berlin",
                253_402_300_799,
                "+10000-01-01 00:59:59 +0100 CET",
            ),
            (
                "Australia/Lord_Howe",
                1_775_315_700,
                "2026-04-05 01:45:00 +1030 +1030",
            ),
        ];
        for &(z, t, want) in cases {
            assert_eq!(show(zone(z), t), want, "TZ={z:?} @{t}");
        }
        let abs = format!("{}/Asia/Tokyo", fixtures());
        assert_eq!(
            show(zone(&abs), 1_783_000_000),
            "2026-07-02 22:46:40 +0900 JST"
        );
    }

    /// api-0.120: no `/usr/share/zoneinfo` (scratch) → a zone name comes from the
    /// compiled-in 2026f zones; with the directory there, glibc's answer (`Asia/Nowhere` is a
    /// POSIX string: UTC, abbreviation "Asia") is unchanged, and so is a `TZDIR` the user set.
    #[test]
    fn compiled_in_zones_only_without_zoneinfo() {
        let lt = Path::new("/nonexistent/localtime");
        let off = |z: &Zone, t: i64| match z {
            Zone::File(f, _) => {
                let i = f
                    .transitions
                    .iter()
                    .rposition(|&x| x <= t)
                    .map_or(0, |i| f.idxs[i] as usize);
                (f.types[i].offset, f.types[i].abbr.clone())
            }
            Zone::Fixed(o, n) => (*o, n.to_string()),
            _ => (i32::MIN, String::new()),
        };
        let z = read_zone_with(Some(b"Asia/Tokyo"), None, lt, || false);
        assert_eq!(off(&z, 1_700_000_000), (9 * 3600, "JST".into()));
        let z = read_zone_with(Some(b"Asia/Kolkata"), None, lt, || false);
        assert_eq!(off(&z, 1_700_000_000), (19800, "IST".into()));
        // exact names only, and never with zoneinfo present or TZDIR set
        assert!(!matches!(
            read_zone_with(Some(b"asia/tokyo"), None, lt, || false),
            Zone::File(..)
        ));
        assert!(!matches!(
            read_zone_with(Some(b"Asia/Tokyo"), Some(b"/nonexistent"), lt, || false),
            Zone::File(..)
        ));
        assert!(!matches!(
            read_zone_with(Some(b"Asia/Nowhere"), None, lt, || true),
            Zone::File(..)
        ));
        // TZ unset with no /etc/localtime stays UTC
        assert!(matches!(
            read_zone_with(None, None, lt, || false),
            Zone::Fixed(0, _)
        ));
    }

    #[test]
    fn unset_tz_reads_the_localtime_file() {
        let ny = format!("{}/America/New_York", fixtures());
        let t = Tz::from_env_with_default(None, None, Path::new(&ny));
        assert_eq!(show(t, 1_783_000_000), "2026-07-02 09:46:40 -0400 EDT");
        let t = Tz::from_env_with_default(None, None, Path::new("/nonexistent"));
        assert_eq!(show(t, 1_783_000_000), "2026-07-02 13:46:40 +0000 UTC");
    }

    #[test]
    fn mktime_and_exact_local_times() {
        let ny = zone("America/New_York");
        let c = |y, mo, d, h, mi| CivilTime {
            year: y,
            month: mo,
            day: d,
            hour: h,
            minute: mi,
            second: 0,
        };
        // the gap: glibc answers 03:30 EDT, which is not the requested time
        assert_eq!(ny.mktime(c(2026, 3, 8, 2, 30), None), Some(1_772_955_000));
        assert_eq!(ny.local_to_utc(c(2026, 3, 8, 2, 30), None), None);
        assert_eq!(
            ny.local_to_utc(c(2026, 11, 1, 1, 30), None),
            Some(1_793_511_000)
        );
        assert_eq!(
            ny.local_to_utc(c(2026, 11, 1, 1, 30), Some(false)),
            Some(1_793_514_600)
        );
        assert_eq!(ny.local_to_utc(c(2026, 1, 15, 12, 0), Some(true)), None);
        // normalisation: month 13, second 75
        let t = ny.mktime(
            CivilTime {
                second: 75,
                ..c(2025, 13, 1, 0, 0)
            },
            None,
        );
        assert_eq!(
            t,
            ny.mktime(
                CivilTime {
                    second: 15,
                    ..c(2026, 1, 1, 0, 1)
                },
                None
            )
        );
        assert!(ny.is_dst_at(1_783_000_000) && !ny.is_dst_at(1_767_000_000));
        assert_eq!(ny.offset_at(1_783_000_000), -14_400);
        assert!(!ny.is_fixed() && Tz::utc().is_fixed());
        assert_eq!(zone("America/New_York"), ny);
        assert_ne!(zone("America/Chicago"), ny);
    }

    #[test]
    fn parse_supported() {
        let cases = [
            ("UTC", 0, "UTC"),
            ("UTC0", 0, "UTC"),
            ("UTC+0", 0, "UTC"),
            (":UTC", 0, "UTC"),
            ("GMT", 0, "GMT"),
            ("Etc/UTC", 0, "UTC"),
            ("", 0, "Universal"),
            ("UTC-5:30", 19_800, "UTC"),
            ("<+0530>-5:30", 19_800, "+0530"),
            ("IST-5:30", 19_800, "IST"),
            ("EST5", -18_000, "EST"),
            ("FOO3", -10_800, "FOO"),
            ("FOO-3:15:20", 11_720, "FOO"),
            ("<-03>3", -10_800, "-03"),
            ("UTC-14", 50_400, "UTC"),
            ("UTC+1:00:07", -3607, "UTC"),
            ("ABCDEFGHIJ-1", 3600, "ABCDEFGHIJ"),
            ("UTC+24", -86_400, "UTC"),
        ];
        for (s, off, abbr) in cases {
            let tz = Tz::parse(s).unwrap_or_else(|| panic!("{s:?}"));
            assert_eq!((tz.offset_secs(), tz.abbreviation()), (off, abbr), "{s:?}");
        }
    }

    #[test]
    fn parse_unsupported() {
        for s in [
            "EST5EDT",
            "Asia/Kolkata",
            "AB1",
            "A1",
            "FOO",
            "UTC+25",
            "UTC-5:60",
            "UTC-5:",
            "UTC-123",
            "<+0530",
            "<a b>1",
            ":Asia/Kolkata",
            "UTC-1:2:3:4",
            "ABCDEFGHIJKLMNOP1",
            "5",
        ] {
            assert_eq!(Tz::parse(s), None, "{s:?}");
        }
    }

    #[test]
    fn fixed_and_abbreviations() {
        assert_eq!(Tz::fixed(0), Tz::utc());
        assert_eq!(Tz::fixed(19_800).abbreviation(), "+0530");
        assert_eq!(Tz::fixed(-10_800).abbreviation(), "-03");
        assert_eq!(Tz::fixed(3_723).abbreviation(), "+010203");
        assert_eq!(Tz::fixed(1_000_000).offset_secs(), 86_400);
        assert_eq!(Tz::default(), Tz::utc());
        let t = Tz::fixed(3600).with_abbreviation("CET");
        assert_eq!(
            t.map(|t| (t.offset_secs(), t.abbreviation().to_owned())),
            Some((3600, "CET".into()))
        );
        assert_eq!(Tz::utc().with_abbreviation("ABCDEFGHIJKLMNOPQ"), None);
    }
}
