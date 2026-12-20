//! `strftime` with the GNU extensions, as `date +FORMAT`, `ls --time-style=+FORMAT`,
//! `stat --printf` and `du --time-style` use it (gnulib `nstrftime.c`, C/POSIX locale).

use super::calendar::{Tm, breakdown, is_leap};
use super::date::Timestamp;
use super::tz::Tz;

/// Widths beyond this are clamped, so that a hostile `%999999999d` cannot allocate gigabytes
/// (GNU fails with `ERANGE` at `INT_MAX`).
const MAX_WIDTH: usize = 1 << 16;

const DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// Formats `ts_ns` (nanoseconds since the epoch) in zone `tz` like GNU `date +FMT`.
///
/// Supports every conversion of GNU `date` in the C/POSIX locale — `%a %A %b %B %c %C %d %D %e
/// %F %g %G %h %H %I %j %k %l %m %M %n %N %p %P %q %r %R %s %S %t %T %u %U %V %w %W %x %X %y %Y
/// %z %:z %::z %:::z %Z %%` — with the flags `-` (no padding), `_` (spaces), `0` (zeros), `+`
/// (zeros, and a sign on years beyond 4 digits), `^` (upper case), `#` (swap case), a field
/// width (`%10Y`, `%3N`), and the `E`/`O` modifiers. Malformed or unknown conversions are copied
/// to the output literally, padded to the field width, exactly as GNU does (`%Q` → `%Q`,
/// `%5Q` → `  %5Q`).
///
/// This is gnulib's `nstrftime` as GNU `ls`, `stat` and `date` use it, including the parts it
/// delegates to glibc (`%c`, `%x`, `%X` and most `E`/`O` forms: glibc's unpadded `%Y` in `%c`,
/// its floor-division `%y` in `%x` for negative years). One `date`-only quirk is left to the
/// caller: GNU `date` rewrites `%-N` to `%9N` (its clock resolution) before formatting, whereas
/// here, as in `ls --time-style=+%-N`, `%-N` drops trailing zeros.
pub fn format_gnu_time(fmt: &str, ts_ns: i64, tz: Tz) -> String {
    format_gnu_time_ts(fmt, Timestamp::from_nanos(ts_ns), tz)
}

/// Like [`format_gnu_time`] for a [`Timestamp`], whose range covers every year GNU can print
/// (`date -d @-62135596800` is 0001-01-01).
pub fn format_gnu_time_ts(fmt: &str, ts: Timestamp, tz: Tz) -> String {
    // The offset and abbreviation in effect at this instant (`tm_gmtoff`, `tm_zone`).
    let tz = tz.at(ts.secs);
    let tm = breakdown(ts.secs, ts.nanos, &tz);
    let ctx = Ctx {
        tm,
        secs: ts.secs,
        tz: &tz,
    };
    let mut out = String::with_capacity(fmt.len() + 16);
    ctx.format(&mut out, fmt, false, 0, None);
    out
}

struct Ctx<'a> {
    tm: Tm,
    secs: i64,
    tz: &'a Tz,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    Keep,
    Upper,
    Lower,
}

/// Appends `s` padded on the left to `width` bytes (GNU's `width_add`/`cpy`).
fn add(out: &mut String, s: &str, width: Option<usize>, pad: u8, case: Case) {
    if let Some(w) = width
        && pad != b'-'
    {
        let n = s.len();
        if n < w {
            let c = if pad == b'0' || pad == b'+' { '0' } else { ' ' };
            out.extend(std::iter::repeat_n(c, w - n));
        }
    }
    match case {
        Case::Keep => out.push_str(s),
        Case::Upper => out.push_str(&s.to_ascii_uppercase()),
        Case::Lower => out.push_str(&s.to_ascii_lowercase()),
    }
}

/// GNU's `do_number_sign_and_padding`.
fn add_number(
    out: &mut String,
    digits_str: &str,
    negative: bool,
    plus: bool,
    digits: usize,
    width: Option<usize>,
    pad: u8,
) {
    let pad = if pad == 0 { b'0' } else { pad };
    let mut width = width.unwrap_or(digits);
    let sign = if negative {
        Some('-')
    } else if plus {
        Some('+')
    } else {
        None
    };
    let numlen = digits_str.len();
    if let Some(sc) = sign {
        let shortage = width.saturating_sub(1 + numlen);
        let padding = if pad == b'-' { 0 } else { shortage };
        if pad == b'_' {
            out.extend(std::iter::repeat_n(' ', padding));
            width -= padding;
        }
        out.push(sc);
        width = width.saturating_sub(1);
    }
    add(out, digits_str, Some(width), pad, Case::Keep);
}

/// The ISO 8601 week-based-year helper from gnulib (`iso_week_days`).
fn iso_week_days(yday: i64, wday: i64) -> i64 {
    const BIG_ENOUGH_MULTIPLE_OF_7: i64 = (366 / 7 + 2) * 7;
    yday - (yday - wday + 4 + BIG_ENOUGH_MULTIPLE_OF_7) % 7 + 4 - 1
}

impl Ctx<'_> {
    /// Returns (year_adjust, iso week number).
    fn iso_week(&self) -> (i64, i64) {
        let year = self.tm.year;
        let yday = i64::from(self.tm.yday);
        let wday = i64::from(self.tm.wday);
        let mut days = iso_week_days(yday, wday);
        let mut adjust = 0;
        if days < 0 {
            adjust = -1;
            days = iso_week_days(yday + 365 + i64::from(is_leap(year - 1)), wday);
        } else {
            let d = iso_week_days(yday - (365 + i64::from(is_leap(year))), wday);
            if d >= 0 {
                adjust = 1;
                days = d;
            }
        }
        (adjust, days / 7 + 1)
    }

    /// Formats `fmt`; `upcase` and `yr_spec` are inherited by sub-formats such as `%c`.
    /// `first_width` is the width given to the first conversion (GNU's `%F` sub-width).
    fn format(
        &self,
        out: &mut String,
        fmt_str: &str,
        upcase: bool,
        yr_spec: u8,
        first_width: Option<usize>,
    ) {
        let fmt = fmt_str.as_bytes();
        let mut inherited_width = first_width;
        let mut i = 0;
        while i < fmt.len() {
            if fmt[i] != b'%' {
                // Copy a run of literal text (keeps UTF-8 intact).
                let start = i;
                while i < fmt.len() && fmt[i] != b'%' {
                    i += 1;
                }
                // `start` and `i` sit on ASCII bytes or the ends, so these are char boundaries.
                let lit = fmt_str.get(start..i).unwrap_or_default();
                if upcase {
                    out.push_str(&lit.to_ascii_uppercase());
                } else {
                    out.push_str(lit);
                }
                continue;
            }
            let percent = i;
            i += 1;
            let mut pad: u8 = 0;
            let mut to_upper = upcase;
            let mut change_case = false;
            while let Some(&c) = fmt.get(i) {
                match c {
                    b'_' | b'-' | b'0' | b'+' => pad = c,
                    b'^' => to_upper = true,
                    b'#' => change_case = true,
                    _ => break,
                }
                i += 1;
            }
            let mut width: Option<usize> = inherited_width.take();
            if fmt.get(i).is_some_and(u8::is_ascii_digit) {
                let mut w: usize = 0;
                while let Some(&d) = fmt.get(i).filter(|d| d.is_ascii_digit()) {
                    w = w.saturating_mul(10).saturating_add(usize::from(d - b'0'));
                    i += 1;
                }
                width = Some(w.min(MAX_WIDTH));
            }
            let mut modifier = 0u8;
            if let Some(&c @ (b'E' | b'O')) = fmt.get(i) {
                modifier = c;
                i += 1;
            }
            let Some(&conv) = fmt.get(i) else {
                // "%" (with flags) at the end of the format: copied literally.
                let spec = fmt_str.get(percent..).unwrap_or_default();
                bad_format(out, spec, spec.len(), width, pad, to_upper);
                return;
            };
            let st = Spec {
                pad,
                width,
                to_upper,
                change_case,
                modifier,
                yr_spec,
            };
            let mut end = i + 1;
            let ok = match conv {
                b'%' => {
                    if i - 1 != percent {
                        // "%5%": GNU copies "%5" and then rescans the final '%'.
                        end = i;
                        false
                    } else {
                        out.push('%');
                        true
                    }
                }
                b':' => {
                    let mut colons = 1;
                    while fmt.get(i + colons) == Some(&b':') {
                        colons += 1;
                    }
                    if fmt.get(i + colons) != Some(&b'z') || colons > 3 {
                        if fmt.get(i + colons) == Some(&b'z') {
                            end = i + colons + 1;
                        }
                        false
                    } else {
                        end = i + colons + 1;
                        if modifier == b'O' && !self.negative_offset() {
                            // gnulib passes " %O:" to the C library, which echoes it.
                            let case = if to_upper { Case::Upper } else { Case::Keep };
                            add(out, "%O:", width, pad, case);
                        } else {
                            self.tz_offset(out, &st, colons);
                        }
                        true
                    }
                }
                _ => self.conversion(out, conv, &st),
            };
            // GNU pads a malformed conversion as the bytes up to its first conversion byte; a
            // multi-byte "conversion character" is then copied whole.
            let pad_len = end - percent;
            while !fmt_str.is_char_boundary(end) {
                end += 1;
            }
            if !ok {
                // gnulib applies `#` to %b/%B/%h before it rejects the modifier.
                let upper = to_upper || (change_case && matches!(conv, b'b' | b'B' | b'h'));
                let spec = fmt_str.get(percent..end).unwrap_or_default();
                bad_format(out, spec, pad_len, width, pad, upper);
            }
            i = end;
        }
    }

    /// One conversion; returns false for "bad format" (copied literally by the caller).
    fn conversion(&self, out: &mut String, conv: u8, st: &Spec) -> bool {
        let tm = &self.tm;
        let m = st.modifier;
        let text_case = |lower_on_change: bool| -> Case {
            if st.change_case {
                if lower_on_change {
                    Case::Lower
                } else {
                    Case::Upper
                }
            } else if st.to_upper {
                Case::Upper
            } else {
                Case::Keep
            }
        };
        let num = |out: &mut String, digits: usize, v: i64, space: bool| {
            let pad = if st.pad == 0 && space { b'_' } else { st.pad };
            add_number(
                out,
                &v.unsigned_abs().to_string(),
                v < 0,
                false,
                digits,
                st.width,
                pad,
            );
        };
        let hour12 = if tm.hour % 12 == 0 { 12 } else { tm.hour % 12 };
        if rejects_modifier(m, conv) {
            return false;
        }
        if let Some(text) = self.underlying(conv, m) {
            let case = if st.to_upper { Case::Upper } else { Case::Keep };
            add(out, &text, st.width, st.pad, case);
            return true;
        }
        match conv {
            b'a' | b'A' => {
                let d = DAYS[tm.wday as usize];
                let s = if conv == b'a' { &d[..3] } else { d };
                add(out, s, st.width, st.pad, text_case(false));
            }
            b'b' | b'h' | b'B' => {
                let mo = MONTHS[(tm.mon - 1) as usize];
                let s = if conv == b'B' { mo } else { &mo[..3] };
                add(out, s, st.width, st.pad, text_case(false));
            }
            b'D' | b'r' | b'R' | b'T' => {
                let sub = match conv {
                    b'D' => "%m/%d/%y",
                    b'T' => "%H:%M:%S",
                    b'r' => "%I:%M:%S %p",
                    _ => "%H:%M",
                };
                let mut s = String::new();
                self.format(&mut s, sub, st.to_upper, st.pad, None);
                add(out, &s, st.width, st.pad, Case::Keep);
            }
            b'F' => {
                let (pad, sub_width) = if st.pad == 0 && st.width.is_none() {
                    (b'+', Some(4))
                } else {
                    (st.pad, Some(st.width.map_or(0, |w| w.saturating_sub(6))))
                };
                let mut s = String::new();
                self.format(&mut s, "%Y-%m-%d", st.to_upper, pad, sub_width);
                add(out, &s, st.width, st.pad, Case::Keep);
            }
            b'C' => {
                let y = tm.year;
                let century = if y < 0 {
                    (y - 1900) / 100 + 19
                } else {
                    y / 100
                };
                self.yearish(out, st, 2, y < 0, century.unsigned_abs());
            }
            b'y' => {
                let tm_year = tm.year - 1900;
                let mut yy = tm_year % 100;
                if yy < 0 {
                    yy = if tm_year < -1900 { -yy } else { yy + 100 };
                }
                self.yearish(out, st, 2, false, yy.unsigned_abs());
            }
            b'Y' => {
                self.yearish(out, st, 4, tm.year < 0, tm.year.unsigned_abs());
            }
            b'G' | b'g' | b'V' => {
                let (adjust, week) = self.iso_week();
                match conv {
                    b'G' => {
                        let y = tm.year + adjust;
                        self.yearish(out, st, 4, y < 0, y.unsigned_abs());
                    }
                    b'g' => {
                        let tm_year = tm.year - 1900;
                        let yy = (tm_year % 100 + adjust) % 100;
                        let v = if yy >= 0 {
                            yy
                        } else if tm_year < -1900 - adjust {
                            -yy
                        } else {
                            yy + 100
                        };
                        self.yearish(out, st, 2, false, v.unsigned_abs());
                    }
                    _ => num(out, 2, week, false),
                }
            }
            b'd' | b'e' | b'H' | b'I' | b'k' | b'l' | b'j' | b'm' | b'M' | b'S' | b'u' | b'U'
            | b'W' | b'w' | b'q' => {
                let yday = i64::from(tm.yday);
                let wday = i64::from(tm.wday);
                match conv {
                    b'd' => num(out, 2, i64::from(tm.mday), false),
                    b'e' => num(out, 2, i64::from(tm.mday), true),
                    b'H' => num(out, 2, i64::from(tm.hour), false),
                    b'I' => num(out, 2, i64::from(hour12), false),
                    b'k' => num(out, 2, i64::from(tm.hour), true),
                    b'l' => num(out, 2, i64::from(hour12), true),
                    b'j' => num(out, 3, yday + 1, false),
                    b'm' => num(out, 2, i64::from(tm.mon), false),
                    b'M' => num(out, 2, i64::from(tm.min), false),
                    b'S' => num(out, 2, i64::from(tm.sec), false),
                    b'u' => num(out, 1, (wday + 6) % 7 + 1, false),
                    b'U' => num(out, 2, (yday - wday + 7) / 7, false),
                    b'W' => num(out, 2, (yday - (wday + 6) % 7 + 7) / 7, false),
                    b'w' => num(out, 1, wday, false),
                    _ => num(out, 1, i64::from((tm.mon - 1) / 3 + 1), false),
                }
            }
            b's' => num(out, 1, self.secs, false),
            b'N' => {
                let width = match st.width {
                    Some(w) if w > 0 => w,
                    _ => 9,
                };
                // `_` and `-` drop trailing zeros (0.5 s: `%-N` → `5`, `%_N` → `5        `).
                // GNU `date` itself first rewrites `%-N` to `%9N` (its clock resolution);
                // that is the date applet's job, not this formatter's.
                let strip = st.pad == b'_' || st.pad == b'-';
                let mut n = tm.nsec;
                let mut ndigs = 9usize;
                while width < ndigs || (strip && ndigs > 1 && n % 10 == 0) {
                    ndigs -= 1;
                    n /= 10;
                }
                let digits = format!("{n:0ndigs$}");
                out.push_str(&digits);
                if st.pad != b'-' && width > ndigs {
                    let c = if st.pad == b'_' { ' ' } else { '0' };
                    out.extend(std::iter::repeat_n(c, width - ndigs));
                }
            }
            b'n' => add(out, "\n", st.width, st.pad, Case::Keep),
            b't' => add(out, "\t", st.width, st.pad, Case::Keep),
            b'p' | b'P' => {
                let s = if tm.hour >= 12 { "PM" } else { "AM" };
                let case = if conv == b'P' || st.change_case {
                    Case::Lower
                } else if st.to_upper {
                    Case::Upper
                } else {
                    Case::Keep
                };
                add(out, s, st.width, st.pad, case);
            }
            b'z' => self.tz_offset(out, st, 0),
            b'Z' => add(
                out,
                self.tz.abbreviation(),
                st.width,
                st.pad,
                text_case(true),
            ),
            _ => return false,
        }
        true
    }

    /// Formats `fmt` with no inherited flags.
    fn sub(&self, fmt: &str) -> String {
        let mut s = String::new();
        self.format(&mut s, fmt, false, 0, None);
        s
    }

    /// Conversions that gnulib hands to the C library's `strftime` (`%c`, `%x`, `%X`, and most
    /// `E`/`O`-modified ones). glibc formats them without the flags (its own `%Y` is unpadded,
    /// its `%y` and `%C` use floor division); gnulib then pads the result like text.
    fn underlying(&self, conv: u8, m: u8) -> Option<String> {
        let tm = &self.tm;
        let glibc_y = |y: i64| format!("{:02}", y.rem_euclid(100));
        let s = match (m, conv) {
            (_, b'c') => format!("{} {}", self.sub("%a %b %e %H:%M:%S"), tm.year),
            (_, b'x') => format!("{}{}", self.sub("%m/%d/"), glibc_y(tm.year)),
            (_, b'X') => self.sub("%H:%M:%S"),
            // gnulib only defers non-negative numbers to the C library.
            (b'E', b'C') => tm.year.div_euclid(100).to_string(),
            (b'O', b'C') if tm.year >= 0 => (tm.year / 100).to_string(),
            (b'E' | b'O', b'y') => glibc_y(tm.year),
            (b'E', b'Y') => tm.year.to_string(),
            (b'O', b'G') if tm.year + self.iso_week().0 >= 0 => {
                (tm.year + self.iso_week().0).to_string()
            }
            (b'O', b'g') => glibc_y(tm.year + self.iso_week().0),
            (b'O', b'z') if !self.negative_offset() => {
                let d = self.tz.offset_secs();
                let a = d.unsigned_abs() / 60;
                format!(
                    "{}{:02}{:02}",
                    if d < 0 { '-' } else { '+' },
                    a / 60,
                    a % 60
                )
            }
            (b'O', b'q') => "%Oq".to_owned(),
            (
                b'O',
                b'd' | b'e' | b'H' | b'I' | b'j' | b'k' | b'l' | b'm' | b'M' | b'S' | b'u' | b'U'
                | b'V' | b'w' | b'W',
            ) => self.sub(&format!("%{}", char::from(conv))),
            _ => return None,
        };
        Some(s)
    }

    /// GNU's `DO_YEARISH`.
    fn yearish(&self, out: &mut String, st: &Spec, digits: usize, negative: bool, v: u64) {
        let pad = if st.pad == 0 { st.yr_spec } else { st.pad };
        let limit = if digits == 2 { 99 } else { 9999 };
        let plus = pad == b'+' && (v > limit || st.width.is_some_and(|w| digits < w));
        add_number(out, &v.to_string(), negative, plus, digits, st.width, pad);
    }

    /// gnulib prints `-0000` for a zero offset whose abbreviation starts with `-`.
    fn negative_offset(&self) -> bool {
        let diff = self.tz.offset_secs();
        diff < 0 || (diff == 0 && self.tz.abbreviation().starts_with('-'))
    }

    /// `%z`, `%:z`, `%::z`, `%:::z`.
    fn tz_offset(&self, out: &mut String, st: &Spec, colons: usize) {
        let diff = self.tz.offset_secs();
        let negative = self.negative_offset();
        let a = diff.unsigned_abs();
        let (h, m, s) = (a / 3600, a / 60 % 60, a % 60);
        let colons = if colons == 3 {
            if s != 0 {
                2
            } else if m != 0 {
                1
            } else {
                3
            }
        } else {
            colons
        };
        let (digits, text) = match colons {
            0 => (5, (h * 100 + m).to_string()),
            1 => (6, format!("{h}:{m:02}")),
            2 => (9, format!("{h}:{m:02}:{s:02}")),
            _ => (3, h.to_string()),
        };
        add_number(out, &text, negative, !negative, digits, st.width, st.pad);
    }
}

/// `E`/`O` combinations that gnulib treats as a malformed conversion.
fn rejects_modifier(m: u8, conv: u8) -> bool {
    match m {
        b'E' => b"aAbBdDeFgGhHIjklmMNSUVwW".contains(&conv),
        b'O' => b"aAcDFxXY".contains(&conv),
        _ => false,
    }
}

struct Spec {
    pad: u8,
    width: Option<usize>,
    to_upper: bool,
    change_case: bool,
    modifier: u8,
    yr_spec: u8,
}

/// Copies a malformed conversion literally, padded to the field width.
fn bad_format(
    out: &mut String,
    spec: &str,
    pad_len: usize,
    width: Option<usize>,
    pad: u8,
    upper: bool,
) {
    if let Some(w) = width
        && pad != b'-'
        && pad_len < w
    {
        let c = if pad == b'0' || pad == b'+' { '0' } else { ' ' };
        out.extend(std::iter::repeat_n(c, w - pad_len));
    }
    if upper {
        out.push_str(&spec.to_ascii_uppercase());
    } else {
        out.push_str(spec);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: i64 = 1_767_323_045; // 2026-01-02 03:04:05 UTC, a Friday

    fn f(fmt: &str, secs: i64, nanos: u32) -> String {
        format_gnu_time_ts(fmt, Timestamp { secs, nanos }, Tz::utc())
    }

    const ALL: &str = "%a|%A|%b|%B|%c|%C|%d|%D|%e|%F|%g|%G|%h|%H|%I|%j|%k|%l|%m|%M|%n|%N|%p|%P|%r|%R|%s|%S|%t|%T|%u|%U|%V|%w|%W|%x|%X|%y|%Y|%z|%:z|%::z|%:::z|%Z|%%";

    // `LC_ALL=C TZ=UTC date -d @TS +"$ALL"` (GNU 9.4)
    #[test]
    fn every_conversion() {
        let cases: &[(i64, u32, &str)] = &[
            (
                T,
                123_456_789,
                "Fri|Friday|Jan|January|Fri Jan  2 03:04:05 2026|20|02|01/02/26| 2|2026-01-02|26|2026|Jan|03|03|002| 3| 3|01|04|\n|123456789|AM|am|03:04:05 AM|03:04|1767323045|05|\t|03:04:05|5|00|01|5|00|01/02/26|03:04:05|26|2026|+0000|+00:00|+00:00:00|+00|UTC|%",
            ),
            (
                0,
                0,
                "Thu|Thursday|Jan|January|Thu Jan  1 00:00:00 1970|19|01|01/01/70| 1|1970-01-01|70|1970|Jan|00|12|001| 0|12|01|00|\n|000000000|AM|am|12:00:00 AM|00:00|0|00|\t|00:00:00|4|00|01|4|00|01/01/70|00:00:00|70|1970|+0000|+00:00|+00:00:00|+00|UTC|%",
            ),
            (
                -1,
                0,
                "Wed|Wednesday|Dec|December|Wed Dec 31 23:59:59 1969|19|31|12/31/69|31|1969-12-31|70|1970|Dec|23|11|365|23|11|12|59|\n|000000000|PM|pm|11:59:59 PM|23:59|-1|59|\t|23:59:59|3|52|01|3|52|12/31/69|23:59:59|69|1969|+0000|+00:00|+00:00:00|+00|UTC|%",
            ),
            (
                1_735_516_800,
                0,
                "Mon|Monday|Dec|December|Mon Dec 30 00:00:00 2024|20|30|12/30/24|30|2024-12-30|25|2025|Dec|00|12|365| 0|12|12|00|\n|000000000|AM|am|12:00:00 AM|00:00|1735516800|00|\t|00:00:00|1|52|01|1|53|12/30/24|00:00:00|24|2024|+0000|+00:00|+00:00:00|+00|UTC|%",
            ),
            (
                1_609_632_000,
                0,
                "Sun|Sunday|Jan|January|Sun Jan  3 00:00:00 2021|20|03|01/03/21| 3|2021-01-03|20|2020|Jan|00|12|003| 0|12|01|00|\n|000000000|AM|am|12:00:00 AM|00:00|1609632000|00|\t|00:00:00|7|01|53|0|00|01/03/21|00:00:00|21|2021|+0000|+00:00|+00:00:00|+00|UTC|%",
            ),
            (
                -62_135_596_800,
                0,
                "Mon|Monday|Jan|January|Mon Jan  1 00:00:00 1|00|01|01/01/01| 1|0001-01-01|01|0001|Jan|00|12|001| 0|12|01|00|\n|000000000|AM|am|12:00:00 AM|00:00|-62135596800|00|\t|00:00:00|1|00|01|1|01|01/01/01|00:00:00|01|0001|+0000|+00:00|+00:00:00|+00|UTC|%",
            ),
            (
                253_402_300_799,
                0,
                "Fri|Friday|Dec|December|Fri Dec 31 23:59:59 9999|99|31|12/31/99|31|9999-12-31|99|9999|Dec|23|11|365|23|11|12|59|\n|000000000|PM|pm|11:59:59 PM|23:59|253402300799|59|\t|23:59:59|5|52|52|5|52|12/31/99|23:59:59|99|9999|+0000|+00:00|+00:00:00|+00|UTC|%",
            ),
            (
                1_767_355_200,
                500_000_000,
                "Fri|Friday|Jan|January|Fri Jan  2 12:00:00 2026|20|02|01/02/26| 2|2026-01-02|26|2026|Jan|12|12|002|12|12|01|00|\n|500000000|PM|pm|12:00:00 PM|12:00|1767355200|00|\t|12:00:00|5|00|01|5|00|01/02/26|12:00:00|26|2026|+0000|+00:00|+00:00:00|+00|UTC|%",
            ),
        ];
        for &(secs, nanos, want) in cases {
            assert_eq!(f(ALL, secs, nanos), want, "@{secs}");
        }
    }

    // `LC_ALL=C TZ=UTC date -d @1767323045.123456789 +FMT` (GNU 9.4)
    #[test]
    fn flags_and_widths() {
        let cases = [
            ("%-d", "2"),
            ("%_d", " 2"),
            ("%0e", "02"),
            ("%-e", "2"),
            ("%^a", "FRI"),
            ("%^B", "JANUARY"),
            ("%#a", "FRI"),
            ("%#b", "JAN"),
            ("%#Z", "utc"),
            ("%^Z", "UTC"),
            ("%#p", "am"),
            ("%^p", "AM"),
            ("%#P", "am"),
            ("%10Y", "0000002026"),
            ("%-10Y", "2026"),
            ("%_10Y", "      2026"),
            ("%010Y", "0000002026"),
            ("%+4Y", "2026"),
            ("%+Y", "2026"),
            ("%-+5Y", "+2026"),
            ("%3N", "123"),
            ("%-N", "123456789"),
            ("%_N", "123456789"),
            ("%6N", "123456"),
            ("%10N", "1234567890"),
            ("%_3N", "123"),
            ("%-3N", "123"),
            ("%^c", "FRI JAN  2 03:04:05 2026"),
            ("%20c", "Fri Jan  2 03:04:05 2026"),
            ("%020c", "Fri Jan  2 03:04:05 2026"),
            ("%_H", " 3"),
            ("%-H", "3"),
            ("%-j", "2"),
            ("%_j", "  2"),
            ("%5d", "00002"),
            ("%_5d", "    2"),
            ("%-5d", "2"),
            ("%05e", "00002"),
            ("%_m", " 1"),
            ("%-I", "3"),
            ("%q", "1"),
            ("%_z", "   +0"),
            ("%-z", "+0"),
            ("%10z", "+000000000"),
            ("%_10z", "        +0"),
            ("%10:z", "+000000:00"),
            ("%7:z", "+000:00"),
            ("%-s", "1767323045"),
            ("%10s", "1767323045"),
            ("%_10s", "1767323045"),
            ("%^10a", "       FRI"),
            ("%#10a", "       FRI"),
            ("%0_5d", "    2"),
            ("%_05d", "00002"),
            ("%-_5d", "    2"),
            ("%#^a", "FRI"),
            ("%^#a", "FRI"),
            ("%5n", "    \n"),
            ("%5t", "    \t"),
            ("%3S", "005"),
            ("%_3S", "  5"),
            ("%-3S", "5"),
            ("%_-3S", "5"),
            ("%08y", "00000026"),
            ("%_4C", "  20"),
            ("%-4C", "20"),
            ("%20x", "            01/02/26"),
            ("%020x", "00000000000001/02/26"),
            ("%-20x", "01/02/26"),
            ("%020r", "00000000003:04:05 AM"),
            ("%20R", "               03:04"),
            ("%20F", "00000000002026-01-02"),
            ("%_20F", "          2026-01-02"),
            ("%-20F", "2026-01-02"),
            ("%^20F", "00000000002026-01-02"),
            ("%020h", "00000000000000000Jan"),
            ("%^20h", "                 JAN"),
            ("%^x", "01/02/26"),
            ("%Ey", "26"),
            ("%Oy", "26"),
            ("%EY", "2026"),
            ("%Od", "02"),
            ("%5EY", " 2026"),
            ("%5Ey", "   26"),
            ("%5Od", "   02"),
            ("%Ez", "+0000"),
            ("%Oz", "+0000"),
            ("%EC", "20"),
            ("%Ec", "Fri Jan  2 03:04:05 2026"),
            ("%Ex", "01/02/26"),
            ("%EX", "03:04:05"),
            ("%OH", "03"),
            ("%OS", "05"),
            ("%Ou", "5"),
            ("%OV", "01"),
            ("%Ob", "Jan"),
            ("%OB", "January"),
            ("%Y%", "2026%"),
            ("abc%", "abc%"),
            ("plain text", "plain text"),
            ("é %Y", "é 2026"),
            ("%é", "%é"),
            ("%5é", "  %5é"), // padded as the 3 bytes "%5\xc3"
            ("%^é", "%^é"),
        ];
        for (fmt, want) in cases {
            assert_eq!(f(fmt, T, 123_456_789), want, "{fmt:?}");
        }
    }

    // Unknown and malformed conversions are copied literally, padded to the width.
    #[test]
    fn bad_formats_copied() {
        let cases = [
            ("%Q", "%Q"),
            ("%E", "%E"),
            ("%O", "%O"),
            ("%i", "%i"),
            ("%+", "%+"),
            ("%-%", "%-%"),
            ("%", "%"),
            ("%-", "%-"),
            ("%:a", "%:a"),
            ("%:%z", "%:+0000"),
            ("%::", "%::"),
            ("%:::", "%:::"),
            ("%::::", "%::::"),
            ("%:Z", "%:Z"),
            ("%:5z", "%:5z"),
            ("%E5Y", "%E5Y"),
            ("%O5d", "%O5d"),
            ("%EQ", "%EQ"),
            ("%OY", "%OY"),
            ("%EB", "%EB"),
            ("%1%", "%1%"),
            ("%2%", "%2%"),
            ("%3%", " %3%"),
            ("%5%", "   %5%"),
            ("%9%", "       %9%"),
            ("%_9%", "      %_9%"),
            ("%09%", "000000%09%"),
            ("%-9%", "%-9%"),
            ("%5Q", "  %5Q"),
            ("%7Q", "    %7Q"),
            ("%_7Q", "   %_7Q"),
            ("%07Q", "000%07Q"),
            ("%-7Q", "%-7Q"),
            ("%^7Q", "   %^7Q"),
            ("%#7Q", "   %#7Q"),
            ("%7:Q", "    %7:Q"),
            ("%7::Q", "    %7::Q"),
            ("%3Q", "%3Q"),
            ("%4Q", " %4Q"),
            ("%10Q", "      %10Q"),
            ("%7", "     %7"),
            ("%_7", "    %_7"),
            ("%07", "0000%07"),
            ("%5", "   %5"),
            ("%10", "       %10"),
        ];
        for (fmt, want) in cases {
            assert_eq!(f(fmt, T, 123_456_789), want, "{fmt:?}");
        }
    }

    // `TZ=ZONE date -d @1767323045 +'%F %T|%z|%:z|%::z|%:::z|%Z|%-z|%_z|%8z|%_8:z|%s'`
    #[test]
    fn offsets() {
        let fmt = "%F %T|%z|%:z|%::z|%:::z|%Z|%-z|%_z|%8z|%_8:z|%s";
        let cases = [
            (
                "UTC-5:30",
                "2026-01-02 08:34:05|+0530|+05:30|+05:30:00|+05:30|UTC|+530| +530|+0000530|   +5:30|1767323045",
            ),
            (
                "<+0530>-5:30",
                "2026-01-02 08:34:05|+0530|+05:30|+05:30:00|+05:30|+0530|+530| +530|+0000530|   +5:30|1767323045",
            ),
            (
                "FOO-3:15:20",
                "2026-01-02 06:19:25|+0315|+03:15|+03:15:20|+03:15:20|FOO|+315| +315|+0000315|   +3:15|1767323045",
            ),
            (
                "<-03>3",
                "2026-01-02 00:04:05|-0300|-03:00|-03:00:00|-03|-03|-300| -300|-0000300|   -3:00|1767323045",
            ),
            (
                "UTC+1:00:07",
                "2026-01-02 02:03:58|-0100|-01:00|-01:00:07|-01:00:07|UTC|-100| -100|-0000100|   -1:00|1767323045",
            ),
            (
                "<-0045>0:45",
                "2026-01-02 02:19:05|-0045|-00:45|-00:45:00|-00:45|-0045|-45|  -45|-0000045|   -0:45|1767323045",
            ),
        ];
        for (zone, want) in cases {
            let tz = Tz::parse(zone).unwrap_or_else(|| panic!("{zone}"));
            assert_eq!(format_gnu_time(fmt, T * 1_000_000_000, tz), want, "{zone}");
        }
    }

    // Years outside 1000..=9999 (`date -d @TS +FMT`).
    #[test]
    fn extreme_years() {
        let cases: &[(i64, &str, &str)] = &[
            (
                -62_198_755_200,
                "%F %Y %C %y %G %g %c %a",
                "-001-01-01 -001 -0 01 -002 02 Fri Jan  1 00:00:00 -1 Fri",
            ),
            (
                -99_999_999_999,
                "%F %Y %C %y %G %g %_5Y %-Y %05Y %10Y %_C",
                "-1199-02-15 -1199 -11 99 -1199 99 -1199 -1199 -1199 -000001199 -11",
            ),
            (
                -30_610_224_000,
                "%F %Y %C %y %G %g %_5Y %-Y %05Y %10Y %_C %_3C",
                "1000-01-01 1000 10 00 1000 00  1000 1000 01000 0000001000 10  10",
            ),
            (253_402_300_800, "%G %g %C %y %Y", "9999 99 100 00 10000"),
            (-1, "%_10s %010s %-10s %3s", "        -1 -000000001 -1 -01"),
        ];
        for &(secs, fmt, want) in cases {
            assert_eq!(f(fmt, secs, 0), want, "@{secs} {fmt}");
        }
    }

    // E/O modifiers, case flags on malformed conversions, %N trailing zeros, and %c/%x
    // (which gnulib delegates to glibc). `LC_ALL=C TZ=UTC date -d @1767323045.05 +FMT`.
    #[test]
    fn modifiers_and_delegated_conversions() {
        let cases = [
            ("%30c", "      Fri Jan  2 03:04:05 2026"),
            ("%^30c", "      FRI JAN  2 03:04:05 2026"),
            ("%030c", "000000Fri Jan  2 03:04:05 2026"),
            ("%-30c", "Fri Jan  2 03:04:05 2026"),
            ("%12Od", "          02"),
            ("%-12Od", "02"),
            ("%012Oe", "0000000000 2"),
            ("%12EC", "          20"),
            ("%012EC", "000000000020"),
            ("%12Ey", "          26"),
            ("%12Oy", "          26"),
            ("%12EY", "        2026"),
            ("%12OG", "        2026"),
            ("%12Oz", "       +0000"),
            ("%_12Ez", "          +0"),
            ("%Oq", "%Oq"),
            ("%^Oq", "%OQ"),
            ("%12O:z", "         %O:"),
            ("%^Ea", "%^EA"),
            ("%#Ea", "%#Ea"),
            ("%#Eb", "%#EB"),
            ("%^#EB", "%^#EB"),
            ("%^i", "%^I"),
            ("%#i", "%#i"),
            ("%12Ex", "    01/02/26"),
            ("%Es", "1767323045"),
            ("%Ou", "5"),
            ("%12Eq", "000000000001"),
            ("%OS", "05"),
            ("%Ob", "Jan"),
            ("%#Ob", "JAN"),
            // `ls --time-style='+%-N'` (gnulib) prints 05; GNU `date` alone rewrites %-N to %9N.
            ("%-N", "05"),
            ("%_N", "05       "),
            ("%-3N", "05"),
            ("%_12N", "05          "),
            ("%-12N", "05"),
            ("%1N", "0"),
            ("%N", "050000000"),
        ];
        for (fmt, want) in cases {
            assert_eq!(f(fmt, T, 50_000_000), want, "{fmt:?}");
        }
        let years: &[(i64, &str, &str)] = &[
            (-62_198_755_200, "%x", "01/01/99"),
            (-99_999_999_999, "%x", "02/15/01"),
            (-62_135_596_800, "%x", "01/01/01"),
            (-62_198_755_200, "%Ex", "01/01/99"),
            (-62_198_755_200, "%Oy", "99"),
            (-99_999_999_999, "%Oy", "01"),
            (-62_198_755_200, "%Ey", "99"),
            (-62_198_755_200, "%EY", "-1"),
            (-99_999_999_999, "%EY", "-1199"),
            (-62_135_596_800, "%EY", "1"),
            (-62_198_755_200, "%EC", "-1"),
            (-99_999_999_999, "%EC", "-12"),
            (-62_135_596_800, "%EC", "0"),
            (-62_198_755_200, "%OC", "-0"),
            (-99_999_999_999, "%OC", "-11"),
            (-62_135_596_800, "%OC", "0"),
            (-62_198_755_200, "%3OC", "-00"),
            (-62_135_596_800, "%3OC", "  0"),
            (-62_198_755_200, "%OG", "-002"),
            (-62_135_596_800, "%OG", "1"),
            (-62_198_755_200, "%Og", "98"),
            (-99_999_999_999, "%Og", "01"),
            (-99_999_999_999, "%c", "Thu Feb 15 14:13:21 -1199"),
            (-62_135_596_800, "%c", "Mon Jan  1 00:00:00 1"),
            (-62_198_755_200, "%C", "-0"),
            (-62_135_596_800, "%C", "00"),
            (-62_198_755_200, "%y", "01"),
            (-99_999_999_999, "%y", "99"),
            (-62_198_755_200, "%D", "01/01/01"),
            (-99_999_999_999, "%D", "02/15/99"),
        ];
        for &(secs, fmt, want) in years {
            assert_eq!(f(fmt, secs, 0), want, "@{secs} {fmt}");
        }
        // `TZ=ZONE date -d @0 +FMT`: %Oz is delegated only for non-negative offsets.
        let zones = [
            ("<-03>3", "%Oz", "-0300"),
            ("<+0530>-5:30", "%Oz", "+0530"),
            ("<-00>0", "%Oz", "-0000"),
            ("<-03>3", "%_8Oz", "    -300"),
            ("<+0530>-5:30", "%_8Oz", "   +0530"),
            ("<-00>0", "%_8Oz", "      -0"),
            ("<-03>3", "%O:z", "-03:00"),
            ("<+0530>-5:30", "%O:z", "%O:"),
            ("<-00>0", "%O:z", "-00:00"),
            ("<-03>3", "%-Oz", "-300"),
            ("<+0530>-5:30", "%-Oz", "+0530"),
            ("<-00>0", "%-Oz", "-0"),
            ("<-00>0", "%z %:z", "-0000 -00:00"),
        ];
        for (zone, fmt, want) in zones {
            let tz = Tz::parse(zone).unwrap_or_else(|| panic!("{zone}"));
            assert_eq!(format_gnu_time(fmt, 0, tz), want, "{zone} {fmt}");
        }
    }

    #[test]
    fn nanosecond_api_and_huge_width() {
        assert_eq!(format_gnu_time("%s.%N", -1, Tz::utc()), "-1.999999999");
        assert_eq!(format_gnu_time("%F", 0, Tz::fixed(-3600)), "1969-12-31");
        assert_eq!(f("%99999999d", T, 0).len(), MAX_WIDTH);
    }
}
