//! Line comparison: keys, their ordering options, and the last-resort comparison, with GNU
//! `sort`'s semantics (fields, `-b`, `-t`, inheritance of global options, `-s`/`-u`
//! disabling the last resort). Lines are compared without their terminator.

use crate::args::SortArgs;
use crate::gnum;
use crate::keys::{Ignore, Key, NONE};
use crate::md5::Md5;
use crate::upstream::custom_str_cmp::custom_str_cmp;
use crate::upstream::version_cmp::version_cmp;
use gvnix_applet_api::prelude::*;
use std::cmp::Ordering;

/// GNU's `blanks`: `isblank` or newline (a newline is inside a line only with `-z`).
#[inline]
pub fn blank(c: u8) -> bool {
    c == b' ' || c == b'\t' || c == b'\n'
}

/// The numeric conventions of the run's locale (`LC_NUMERIC`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Numeric {
    pub decimal_point: u8,
    pub thousands_sep: Option<u8>,
}

impl Numeric {
    pub const C: Numeric = Numeric {
        decimal_point: b'.',
        thousands_sep: None,
    };

    /// From the locale name: C/POSIX/C.* and unknown names use the C conventions; the
    /// English locales group digits with `,`; a few common ones use `,` as decimal point.
    pub fn for_locale(name: &str) -> Numeric {
        let lang = name.split(['.', '@']).next().unwrap_or("");
        match lang {
            "" | "C" | "POSIX" => Numeric::C,
            l if l.starts_with("en_") => Numeric {
                decimal_point: b'.',
                thousands_sep: Some(b','),
            },
            l if l.starts_with("de_")
                || l.starts_with("es_")
                || l.starts_with("it_")
                || l.starts_with("nl_")
                || l.starts_with("pt_") =>
            {
                Numeric {
                    decimal_point: b',',
                    thousands_sep: Some(b'.'),
                }
            }
            _ => Numeric::C,
        }
    }
}

/// The locale category value in effect (`LC_ALL`, then the category, then `LANG`).
pub fn locale_of(env: &impl Fn(&str) -> Option<String>, category: &str) -> String {
    for k in ["LC_ALL", category, "LANG"] {
        if let Some(v) = env(k).filter(|v| !v.is_empty()) {
            return v;
        }
    }
    "C".to_string()
}

/// Whether a locale name can be one setlocale accepts: `C`, `POSIX`, `C.<codeset>`, or
/// `language[_TERRITORY][.codeset][@modifier]`. Anything else (`not-a-locale`) makes GNU's
/// `setlocale` fail, and sort then runs in the C locale.
pub fn plausible_locale(name: &str) -> bool {
    // api-0.64: the core's rule, shared with `comm` and `ls` (`Collation::for_locale`)
    Collation::is_locale_name(name)
}

/// The locale a category runs in: the named one, or `C` when it cannot be set.
pub fn effective_locale(env: &impl Fn(&str) -> Option<String>, category: &str) -> String {
    let l = locale_of(env, category);
    if plausible_locale(&l) {
        l
    } else {
        "C".to_string()
    }
}

/// Whether a locale name is not the C locale (GNU's `hard_locale`; `C.UTF-8` counts).
pub fn is_hard(name: &str) -> bool {
    name != "C" && name != "POSIX"
}

/// Everything a comparison needs.
pub struct Cmp {
    pub keys: Vec<Key>,
    pub tab: Option<u8>,
    pub reverse: bool,
    pub stable: bool,
    pub unique: bool,
    pub coll: Collation,
    /// `LC_COLLATE` is not C/POSIX (`-R` hashes the key with a NUL, as `strxfrm` gives).
    pub hard: bool,
    pub num: Numeric,
    /// `-R`: the MD5 state seeded with 16 random bytes.
    pub random: Option<Md5>,
    /// The character set is UTF-8 (`--debug` measures text in characters, not bytes).
    pub utf8: bool,
}

impl Cmp {
    pub fn new(
        a: &SortArgs,
        coll: Collation,
        hard: bool,
        num: Numeric,
        random: Option<Md5>,
    ) -> Cmp {
        Cmp {
            keys: a.keys.clone(),
            tab: a.tab,
            reverse: a.reverse,
            stable: a.stable,
            unique: a.unique,
            coll,
            hard,
            num,
            random,
            utf8: true,
        }
    }

    /// The comparator from the parsed arguments, the locale environment (`LC_ALL`,
    /// `LC_COLLATE`, `LC_NUMERIC`, `LC_CTYPE`, `LANG`) and, for `-R`, the 16-byte salt. It
    /// holds nothing from the input, so a worker elsewhere (another thread or machine)
    /// given the same three builds the same order.
    pub fn from_args(
        a: &SortArgs,
        env: impl Fn(&str) -> Option<String>,
        salt: Option<[u8; 16]>,
    ) -> Cmp {
        let collate = effective_locale(&env, "LC_COLLATE");
        let num = Numeric::for_locale(&effective_locale(&env, "LC_NUMERIC"));
        let random = salt.map(|s| {
            let mut m = Md5::new();
            m.update(&s);
            m
        });
        let mut c = Cmp::new(
            a,
            Collation::for_locale(OsStr::new(&collate)),
            is_hard(&collate),
            num,
            random,
        );
        c.utf8 = crate::keys::is_utf8(&effective_locale(&env, "LC_CTYPE"));
        c
    }

    /// The start of `key` in `line` (GNU `begfield`).
    pub fn begfield(&self, line: &[u8], key: &Key) -> usize {
        let lim = line.len();
        let mut p = 0;
        let mut sword = key.sword;
        match self.tab {
            Some(t) => {
                while p < lim && sword > 0 {
                    sword -= 1;
                    while p < lim && line[p] != t {
                        p += 1;
                    }
                    if p < lim {
                        p += 1;
                    }
                }
            }
            None => {
                while p < lim && sword > 0 {
                    sword -= 1;
                    while p < lim && blank(line[p]) {
                        p += 1;
                    }
                    while p < lim && !blank(line[p]) {
                        p += 1;
                    }
                }
            }
        }
        if key.skipsblanks {
            while p < lim && blank(line[p]) {
                p += 1;
            }
        }
        p.saturating_add(key.schar).min(lim)
    }

    /// The end of `key` in `line` (GNU `limfield`).
    pub fn limfield(&self, line: &[u8], key: &Key) -> usize {
        let lim = line.len();
        let mut p = 0;
        let mut eword = key.eword;
        let echar = key.echar;
        if echar == 0 {
            eword = eword.wrapping_add(1);
        }
        match self.tab {
            Some(t) => {
                while p < lim && eword > 0 {
                    eword -= 1;
                    while p < lim && line[p] != t {
                        p += 1;
                    }
                    if p < lim && (eword > 0 || echar > 0) {
                        p += 1;
                    }
                }
            }
            None => {
                while p < lim && eword > 0 {
                    eword -= 1;
                    while p < lim && blank(line[p]) {
                        p += 1;
                    }
                    while p < lim && !blank(line[p]) {
                        p += 1;
                    }
                }
            }
        }
        if echar != 0 {
            if key.skipeblanks {
                while p < lim && blank(line[p]) {
                    p += 1;
                }
            }
            p = p.saturating_add(echar).min(lim);
        }
        p
    }

    /// The key's bytes in `line` (empty when its end comes before its start).
    #[inline]
    pub fn key_range(&self, line: &[u8], key: &Key) -> (usize, usize) {
        let lim = if key.eword != NONE {
            self.limfield(line, key)
        } else {
            line.len()
        };
        let beg = if key.sword != NONE {
            self.begfield(line, key)
        } else {
            let mut b = 0;
            if key.skipsblanks {
                while b < lim && blank(line[b]) {
                    b += 1;
                }
            }
            b
        };
        (beg, lim.max(beg))
    }

    /// Compares two lines on their keys only.
    pub fn keycompare(&self, a: &[u8], b: &[u8]) -> Ordering {
        self.keycompare_from(a, b, 0)
    }

    /// [`Cmp::keycompare`] from the key numbered `first` (0-based) on.
    #[inline]
    pub fn keycompare_from(&self, a: &[u8], b: &[u8], first: usize) -> Ordering {
        for key in self.keys.iter().skip(first) {
            let (ab, al) = self.key_range(a, key);
            let (bb, bl) = self.key_range(b, key);
            let d = self.compare_key(&a[ab..al], &b[bb..bl], key);
            if d != Ordering::Equal {
                return if key.reverse { d.reverse() } else { d };
            }
        }
        Ordering::Equal
    }

    /// Compares two key texts with the key's ordering options.
    pub fn compare_key(&self, ta: &[u8], tb: &[u8], key: &Key) -> Ordering {
        let special = key.is_numeric() || key.month || key.random || key.version;
        if !special && self.coll.is_bytes() {
            return custom_str_cmp(
                ta,
                tb,
                key.ignore == Ignore::NonPrinting,
                key.ignore == Ignore::NonDictionary,
                key.fold,
            );
        }
        // the key with the ignored characters removed and the case folded, as GNU copies it
        let (ca, cb);
        let (ta, tb) = if key.ignore != Ignore::None || key.fold {
            ca = translated(ta, key);
            cb = translated(tb, key);
            (&ca[..], &cb[..])
        } else {
            (ta, tb)
        };
        if key.numeric {
            numcompare(ta, tb, self.num)
        } else if key.general {
            let x = gnum::parse(until_nul(ta), self.num.decimal_point).0;
            let y = gnum::parse(until_nul(tb), self.num.decimal_point).0;
            gnum::compare(&x, &y)
        } else if key.human {
            human_numcompare(ta, tb, self.num)
        } else if key.month {
            month(ta).cmp(&month(tb))
        } else if key.random {
            self.compare_random(ta, tb)
        } else if key.version {
            version_cmp(ta, tb)
        } else if ta.is_empty() || tb.is_empty() {
            (!ta.is_empty()).cmp(&!tb.is_empty())
        } else {
            self.coll.compare(ta, tb)
        }
    }

    /// GNU `compare_random`: the MD5 of the seeded state and the key (in a locale other
    /// than C, the `strxfrm` form of it, which ends in a NUL); ties by the key's bytes.
    fn compare_random(&self, a: &[u8], b: &[u8]) -> Ordering {
        let Some(state) = &self.random else {
            return Ordering::Equal;
        };
        let digest = |k: &[u8]| {
            let mut m = state.clone();
            m.update(k);
            if self.hard && !k.is_empty() && k.last() != Some(&0) {
                m.update(b"\0");
            }
            m.finish()
        };
        digest(a).cmp(&digest(b)).then_with(|| a.cmp(b))
    }

    /// The full comparison: keys, then (unless `-s` or `-u`) the whole line.
    #[inline]
    pub fn compare(&self, a: &[u8], b: &[u8]) -> Ordering {
        if !self.keys.is_empty() {
            let d = self.keycompare(a, b);
            if d != Ordering::Equal || self.unique || self.stable {
                return d;
            }
        }
        let d = self.last_resort(a, b);
        if self.reverse { d.reverse() } else { d }
    }

    #[inline]
    pub fn last_resort(&self, a: &[u8], b: &[u8]) -> Ordering {
        if self.coll.is_bytes() || a.is_empty() || b.is_empty() {
            a.cmp(b)
        } else {
            self.coll.compare(a, b)
        }
    }

    /// Whether [`Cmp::encode`] gives this comparator's exact order (0.1.5, F16's sqlite
    /// store): byte collation (`C`, `C.UTF-8`), no `-R`, and keys whose options are text
    /// (with `-b -d -f -i`) or `-n` without a thousands separator. `-g -h -M -V`, a
    /// locale's collation, field names and a separator for `-n` have no exact byte
    /// encoding: the store stays spill for them.
    pub fn encodable(&self) -> bool {
        self.coll.is_bytes()
            && self.random.is_none()
            && self.keys.iter().all(|k| {
                k.field.is_none()
                    && !k.general
                    && !k.human
                    && !k.month
                    && !k.random
                    && !k.version
                    && (!k.numeric || self.num.thousands_sep.is_none())
            })
    }

    /// Bytes whose `memcmp` order is [`Cmp::compare`]'s order on lines `encodable` allows
    /// (equal bytes for lines that compare equal). Each key as it is compared, inverted
    /// for `-r`; then, unless `-s` or `-u`, the whole line, inverted for the global `-r`
    /// (GNU's last-resort comparison).
    pub fn encode(&self, line: &[u8], out: &mut Vec<u8>) {
        if !self.keys.is_empty() {
            for key in &self.keys {
                let (b, l) = self.key_range(line, key);
                let t = &line[b..l];
                let at = out.len();
                if key.numeric {
                    let tr;
                    let t = if key.ignore != Ignore::None || key.fold {
                        tr = translated(t, key);
                        &tr[..]
                    } else {
                        t
                    };
                    encode_num(t, self.num, out);
                } else {
                    // custom_str_cmp: the bytes that are not ignored, upper-cased with -f
                    let kept = t.iter().copied().filter(|&c| keep_char(c, key.ignore));
                    put_text(
                        out,
                        kept.map(|c| if key.fold { c.to_ascii_uppercase() } else { c }),
                    );
                }
                if key.reverse {
                    for x in &mut out[at..] {
                        *x = !*x;
                    }
                }
            }
            if self.unique || self.stable {
                return;
            }
        }
        let at = out.len();
        put_text(out, line.iter().copied());
        if self.reverse {
            for x in &mut out[at..] {
                *x = !*x;
            }
        }
    }

    /// Whether the plain byte comparison of whole lines is the whole story (the fast path).
    pub fn plain_bytes(&self) -> bool {
        self.keys.is_empty() && self.coll.is_bytes()
    }
}

/// The text up to the first NUL (GNU's numeric parsers read NUL-terminated copies).
fn until_nul(s: &[u8]) -> &[u8] {
    match memchr::memchr(0, s) {
        Some(i) => &s[..i],
        None => s,
    }
}

/// `custom_str_cmp`'s filter: whether `-d`/`-i` keep byte `c`.
fn keep_char(c: u8, ignore: Ignore) -> bool {
    match ignore {
        Ignore::None => true,
        Ignore::NonPrinting => !c.is_ascii_control() && c.is_ascii(),
        Ignore::NonDictionary => c.is_ascii_alphanumeric() || matches!(c, b' ' | b'\t' | b'\n'),
    }
}

/// Order-preserving bytes, the end marked: `0x00` is `0x00 0xFF`, the end `0x00 0x00` (a
/// shorter text sorts first, as `memcmp` of the text does).
fn put_text(out: &mut Vec<u8>, b: impl Iterator<Item = u8>) {
    for c in b {
        out.push(c);
        if c == 0 {
            out.push(0xFF);
        }
    }
    out.extend_from_slice(&[0, 0]);
}

/// `numcompare`'s order as bytes (no thousands separator): zero, else the sign, then the
/// magnitude as (integer digit count, integer digits, fraction digits without trailing
/// zeros, an end), inverted for a negative number.
fn encode_num(s: &[u8], num: Numeric, out: &mut Vec<u8>) {
    let p = num_parts(skip_blanks(s), num);
    if is_zero(&p) {
        out.push(0x01);
        return;
    }
    out.push(if p.neg { 0x00 } else { 0x02 });
    let at = out.len();
    out.extend_from_slice(&(p.int.len() as u64).to_be_bytes());
    out.extend_from_slice(p.int);
    out.extend_from_slice(trim_zeros(p.frac));
    out.push(0x00);
    if p.neg {
        for x in &mut out[at..] {
            *x = !*x;
        }
    }
}

fn translated(s: &[u8], key: &Key) -> Vec<u8> {
    s.iter()
        .copied()
        .filter(|&c| match key.ignore {
            Ignore::None => true,
            Ignore::NonPrinting => !c.is_ascii_control() && c.is_ascii(),
            Ignore::NonDictionary => c.is_ascii_alphanumeric() || blank(c),
        })
        .map(|c| if key.fold { c.to_ascii_uppercase() } else { c })
        .collect()
}

fn skip_blanks(s: &[u8]) -> &[u8] {
    let n = s.iter().take_while(|&&c| blank(c)).count();
    &s[n..]
}

/// A number's parts as GNU's `strnumcmp` sees them: the sign, the integer digits (no
/// leading zeros, thousands separators dropped) and the fraction digits.
struct NumParts<'a> {
    neg: bool,
    int: &'a [u8],
    int_has_sep: bool,
    frac: &'a [u8],
}

fn num_parts(s: &[u8], num: Numeric) -> NumParts<'_> {
    let mut i = 0;
    let neg = s.first() == Some(&b'-');
    if neg {
        i = 1;
    }
    let sep = num.thousands_sep;
    let is_sep = |c: u8| sep == Some(c);
    // leading zeros and separators
    while i < s.len() && (s[i] == b'0' || is_sep(s[i])) {
        i += 1;
    }
    let int_start = i;
    let mut int_has_sep = false;
    while i < s.len() && (s[i].is_ascii_digit() || (is_sep(s[i]) && i > int_start)) {
        int_has_sep |= is_sep(s[i]);
        i += 1;
    }
    let mut int = &s[int_start..i];
    // trailing separators are not part of the number's digits (they are skipped)
    while let Some((&last, rest)) = int.split_last() {
        if is_sep(last) {
            int = rest;
        } else {
            break;
        }
    }
    let mut frac: &[u8] = &[];
    if i < s.len() && s[i] == num.decimal_point {
        let fs = i + 1;
        let mut j = fs;
        while j < s.len() && s[j].is_ascii_digit() {
            j += 1;
        }
        frac = &s[fs..j];
    }
    NumParts {
        neg,
        int,
        int_has_sep,
        frac,
    }
}

fn digits_cmp(a: &NumParts<'_>, b: &NumParts<'_>, sep: Option<u8>) -> Ordering {
    // integer magnitudes: digit count, then digits
    let ord = if a.int_has_sep || b.int_has_sep {
        let da = a.int.iter().filter(|&&c| Some(c) != sep);
        let db = b.int.iter().filter(|&&c| Some(c) != sep);
        let (na, nb) = (da.clone().count(), db.clone().count());
        na.cmp(&nb).then_with(|| da.cmp(db))
    } else {
        a.int.len().cmp(&b.int.len()).then_with(|| a.int.cmp(b.int))
    };
    ord.then_with(|| {
        // fractions: trailing zeros do not count
        let fa = trim_zeros(a.frac);
        let fb = trim_zeros(b.frac);
        fa.cmp(fb)
    })
}

fn trim_zeros(f: &[u8]) -> &[u8] {
    let n = f.iter().rev().take_while(|&&c| c == b'0').count();
    &f[..f.len() - n]
}

fn is_zero(p: &NumParts<'_>) -> bool {
    // after the leading-zero and separator skip, a non-empty `int` starts with a byte that
    // is neither `0` nor the separator, so "all zero digits" is "int empty"
    p.int.is_empty() && p.frac.iter().all(|&c| c == b'0')
}

/// `-n`: GNU's `numcompare` (leading blanks, an optional `-`, digits with the locale's
/// thousands separator, a decimal fraction; no `+`, no exponent). Not a number = 0.
pub fn numcompare(a: &[u8], b: &[u8], num: Numeric) -> Ordering {
    if num.thousands_sep.is_none() {
        return numcompare_c(skip_blanks(a), skip_blanks(b), num.decimal_point);
    }
    let a = num_parts(skip_blanks(a), num);
    let b = num_parts(skip_blanks(b), num);
    let sep = num.thousands_sep;
    let za = is_zero(&a);
    let zb = is_zero(&b);
    let sa = if za {
        0
    } else if a.neg {
        -1
    } else {
        1
    };
    let sb = if zb {
        0
    } else if b.neg {
        -1
    } else {
        1
    };
    if sa != sb || sa == 0 {
        return sa.cmp(&sb);
    }
    let m = digits_cmp(&a, &b, sep);
    if sa < 0 { m.reverse() } else { m }
}

/// `numcompare` for the common case: no thousands separator (the C locale's numbers, and
/// every `en_*` code except where it groups). One pass per side, no rescans.
#[inline]
fn numcompare_c(a: &[u8], b: &[u8], dp: u8) -> Ordering {
    let a = num_parts_c(a, dp);
    let b = num_parts_c(b, dp);
    let za = a.1.is_empty() && a.2.iter().all(|&c| c == b'0');
    let zb = b.1.is_empty() && b.2.iter().all(|&c| c == b'0');
    let sa = if za {
        0
    } else if a.0 {
        -1
    } else {
        1
    };
    let sb = if zb {
        0
    } else if b.0 {
        -1
    } else {
        1
    };
    if sa != sb || sa == 0 {
        return sa.cmp(&sb);
    }
    let m =
        a.1.len()
            .cmp(&b.1.len())
            .then_with(|| a.1.cmp(b.1))
            .then_with(|| trim_zeros(a.2).cmp(trim_zeros(b.2)));
    if sa < 0 { m.reverse() } else { m }
}

/// The [`num_prefix`] of a zero value (no number at all, or all zero digits).
pub const ZERO_NUM_PREFIX: u64 = 0x0100_0000_0000_0000;

/// An order-preserving prefix of a `-n` key's order (job 357): the sign class, then the
/// count of integer digits (saturating at 2^24-1), then the first four integer digits,
/// packed big-endian in the 56 bits below the sign byte, and inverted over all 56 of them
/// for a negative number (a bigger magnitude orders first).
/// Keys with **different** prefixes are ordered as [`numcompare`] orders them; equal
/// prefixes say nothing and the caller falls back to the full comparison (as an
/// equal [`Enc::pre`] does for a byte key). Only for a key without a thousands separator
/// and without ignore/fold options, the text as [`num_parts_c`] reads it (blanks skipped).
pub fn num_prefix(s: &[u8], dp: u8) -> u64 {
    let mut i = 0;
    while i < s.len() && blank(s[i]) {
        i += 1;
    }
    let neg = s.get(i) == Some(&b'-');
    if neg {
        i += 1;
    }
    while i < s.len() && s[i] == b'0' {
        i += 1;
    }
    let start = i;
    while i < s.len() && s[i].is_ascii_digit() {
        i += 1;
    }
    let len = i - start;
    let (sign, mag);
    if len == 0 {
        // no integer digits: zero exactly when the fraction (if any) is all `0`
        let mut zero = true;
        let mut j = i;
        if j < s.len() && s[j] == dp {
            j += 1;
            while j < s.len() && s[j] == b'0' {
                j += 1;
            }
            zero = j == s.len() || !s[j].is_ascii_digit();
        }
        if zero {
            return ZERO_NUM_PREFIX;
        }
        // a fraction-only value (.5): no digits in the prefix, the fallback decides
        sign = if neg { 0x00 } else { 0x02 };
        mag = if neg { 0x00FF_FFFF_FFFF_FFFF } else { 0 };
    } else {
        let len_field = (len as u64).min(0x00FF_FFFF);
        let mut digits = 0u64;
        if len_field < 0x00FF_FFFF {
            for (k, &c) in s[start..i].iter().take(4).enumerate() {
                digits |= (c as u64) << (24 - 8 * k);
            }
        }
        let m = (len_field << 32) | digits;
        // the magnitude is 56 bits (24-bit count + 32-bit digits): the inverted form
        // must cover all of them (job 358: a 40-bit mask dropped the count's top bits)
        mag = if neg { !m & 0x00FF_FFFF_FFFF_FFFF } else { m };
        sign = if neg { 0x00 } else { 0x02 };
    }
    (sign as u64) << 56 | mag
}

/// `(negative, integer digits, fraction digits)` of one side, as [`num_parts`] sees it
/// without a thousands separator: the sign, the digits without their leading zeros, and
/// the fraction after the decimal point.
#[inline]
fn num_parts_c(s: &[u8], dp: u8) -> (bool, &[u8], &[u8]) {
    let mut i = 0;
    let neg = s.first() == Some(&b'-');
    if neg {
        i = 1;
    }
    while i < s.len() && s[i] == b'0' {
        i += 1;
    }
    let start = i;
    while i < s.len() && s[i].is_ascii_digit() {
        i += 1;
    }
    let mut frac: &[u8] = &[];
    if i < s.len() && s[i] == dp {
        let fs = i + 1;
        let mut j = fs;
        while j < s.len() && s[j].is_ascii_digit() {
            j += 1;
        }
        frac = &s[fs..j];
    }
    (neg, &s[start..i], frac)
}

/// The order of magnitude of a human-readable number's unit (GNU `find_unit_order`):
/// `K`/`k` 1, `M` 2 … `Q` 10, negated for a negative number; 0 for no unit or a zero.
fn unit_order(s: &[u8], num: Numeric) -> i32 {
    let neg = s.first() == Some(&b'-');
    let mut i = usize::from(neg);
    let sep = num.thousands_sep;
    let mut max_digit = 0u8;
    let mut ends_with_sep = false;
    while i < s.len() && s[i].is_ascii_digit() {
        max_digit = max_digit.max(s[i]);
        i += 1;
        // one separator at a time may follow a digit
        ends_with_sep = sep.is_some() && s.get(i).copied() == sep;
        if ends_with_sep {
            i += 1;
        }
    }
    let unit = if ends_with_sep {
        // a separator not followed by a digit: no unit
        s.get(i - 1).copied()
    } else {
        if i < s.len() && s[i] == num.decimal_point {
            i += 1;
            while i < s.len() && s[i].is_ascii_digit() {
                max_digit = max_digit.max(s[i]);
                i += 1;
            }
        }
        s.get(i).copied()
    };
    if max_digit <= b'0' {
        return 0;
    }
    let order = match unit {
        Some(b'K' | b'k') => 1,
        Some(b'M') => 2,
        Some(b'G') => 3,
        Some(b'T') => 4,
        Some(b'P') => 5,
        Some(b'E') => 6,
        Some(b'Z') => 7,
        Some(b'Y') => 8,
        Some(b'R') => 9,
        Some(b'Q') => 10,
        _ => 0,
    };
    if neg { -order } else { order }
}

/// `-h`: by unit first (none < K < M < G < T < P < E < Z < Y < R < Q), then as `-n`.
pub fn human_numcompare(a: &[u8], b: &[u8], num: Numeric) -> Ordering {
    let a = skip_blanks(a);
    let b = skip_blanks(b);
    unit_order(a, num)
        .cmp(&unit_order(b, num))
        .then_with(|| numcompare(a, b, num))
}

const MONTHS: [&[u8; 3]; 12] = [
    b"JAN", b"FEB", b"MAR", b"APR", b"MAY", b"JUN", b"JUL", b"AUG", b"SEP", b"OCT", b"NOV", b"DEC",
];

/// `-M`: 1..=12 for a key starting (after blanks) with a month's abbreviation in any
/// case, 0 otherwise; and the length matched (for `--debug`).
pub fn month_len(s: &[u8]) -> (u8, usize) {
    let skip = s.iter().take_while(|&&c| blank(c)).count();
    let t = &s[skip..];
    if t.len() >= 3 {
        let up = [
            t[0].to_ascii_uppercase(),
            t[1].to_ascii_uppercase(),
            t[2].to_ascii_uppercase(),
        ];
        if let Some(i) = MONTHS.iter().position(|m| **m == up) {
            return (i as u8 + 1, skip + 3);
        }
    }
    (0, skip)
}

pub fn month(s: &[u8]) -> u8 {
    month_len(s).0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::tests::p;

    fn cmp_for(argv: &[&str]) -> Cmp {
        Cmp::new(
            &p(argv).unwrap(),
            Collation::bytes(),
            false,
            Numeric::C,
            None,
        )
    }

    fn sorted(argv: &[&str], lines: &[&str]) -> Vec<String> {
        let c = cmp_for(argv);
        let mut v: Vec<&str> = lines.to_vec();
        if c.stable || c.unique {
            v.sort_by(|a, b| c.compare(a.as_bytes(), b.as_bytes()));
        } else {
            v.sort_unstable_by(|a, b| c.compare(a.as_bytes(), b.as_bytes()));
        }
        v.into_iter().map(String::from).collect()
    }

    #[test]
    fn fields_and_characters() {
        let c = cmp_for(&["-k2,2"]);
        let k = &c.keys[0];
        assert_eq!(c.key_range(b"a bb c", k), (1, 4));
        let c = cmp_for(&["-k2b,2"]);
        assert_eq!(c.key_range(b"a  bb c", &c.keys[0]), (3, 5));
        let c = cmp_for(&["-t,", "-k2,2"]);
        assert_eq!(c.key_range(b"a,bb,c", &c.keys[0]), (2, 4));
        assert_eq!(c.key_range(b"a", &c.keys[0]), (1, 1));
        let c = cmp_for(&["-k1.2,1.3"]);
        assert_eq!(c.key_range(b"abcd", &c.keys[0]), (1, 3));
        let c = cmp_for(&["-k3,2"]);
        assert_eq!(c.key_range(b"a b c", &c.keys[0]), (3, 3));
        let c = cmp_for(&["-t:", "-k2.2,2.3"]);
        assert_eq!(c.key_range(b"x:abcd", &c.keys[0]), (3, 5));
    }

    #[test]
    fn numeric_order() {
        let n = |a: &str, b: &str| numcompare(a.as_bytes(), b.as_bytes(), Numeric::C);
        assert_eq!(n("2", "10"), Ordering::Less);
        assert_eq!(n("-2", "-10"), Ordering::Greater);
        assert_eq!(n("-0", "0"), Ordering::Equal);
        assert_eq!(n("", "0"), Ordering::Equal);
        assert_eq!(n("abc", "-.0"), Ordering::Equal);
        assert_eq!(n("1.5", "1.50"), Ordering::Equal);
        assert_eq!(n("1.05", "1.5"), Ordering::Less);
        assert_eq!(n(".5", "0.5"), Ordering::Equal);
        assert_eq!(n("007", "7"), Ordering::Equal);
        assert_eq!(n("+1", "0"), Ordering::Equal, "no + sign");
        assert_eq!(n(" \t3", "3"), Ordering::Equal);
        assert_eq!(
            n("1,000", "2"),
            Ordering::Less,
            "no thousands separator in C"
        );
        let en = Numeric::for_locale("en_US.UTF-8");
        assert_eq!(numcompare(b"1,000", b"2", en), Ordering::Greater);
        assert_eq!(numcompare(b"1,,0", b"10", en), Ordering::Equal);
        assert_eq!(n("-1", "-0.5"), Ordering::Less);
        assert_eq!(n("-", "0"), Ordering::Equal);
    }

    /// job 357: the per-line prefix never contradicts `numcompare` (different prefixes
    /// order the same way; an equal one may say anything, the fallback decides).
    #[test]
    fn numeric_prefix_matches_numcompare() {
        let rng = gvnix_applet_api::prelude::Rng::new(357);
        let alpha = b"0123456789-.  \t+e,x";
        let mut lines: Vec<Vec<u8>> = (0..400)
            .map(|i| {
                let n = (rng.next_u64() % 20) as usize;
                let mut v: Vec<u8> = (0..n)
                    .map(|_| alpha[(rng.next_u64() % alpha.len() as u64) as usize])
                    .collect();
                if i % 7 == 0 {
                    // long digit runs around the prefix's saturation and window
                    v.extend(std::iter::repeat_n(
                        b'9',
                        1 + (rng.next_u64() % 30) as usize,
                    ));
                }
                v
            })
            .collect();
        // and the edge cases the card names
        for s in [
            "",
            " ",
            "\t",
            "+",
            "-",
            "+5",
            "-0",
            "-0.0",
            ".5",
            "-.5",
            "0.5",
            "0.50",
            "1e3",
            "1,000",
            "007",
            "7",
            "  12",
            "1.2.3",
            "--1",
            "99999999999999999999",
            "0.0001",
            "000.000",
        ] {
            lines.push(s.as_bytes().to_vec());
        }
        // job 358: digit counts around the 24-bit count field and past the 40-bit mask
        // the negative inversion used to have (a 256-digit negative sorted above -1).
        // Generated, not typed; both signs, and the short negatives of the plant check.
        for n in [255usize, 256, 257, 70_000] {
            let head = std::iter::repeat_n(b'9', n).collect::<Vec<u8>>();
            lines.push([b"-".to_vec(), head.clone()].concat());
            lines.push(head);
        }
        for s in ["-1", "-9", "-10"] {
            lines.push(s.as_bytes().to_vec());
        }
        // the sign classes stay separated by the zero prefix: every negative below it,
        // every positive above (job 358 re-check after widening the negative inversion)
        for a in &lines {
            let pa = num_prefix(a, b'.');
            let vs_zero = numcompare(a, b"0", Numeric::C);
            if vs_zero == Ordering::Equal {
                assert_eq!(
                    pa,
                    ZERO_NUM_PREFIX,
                    "{:?} is zero",
                    String::from_utf8_lossy(a)
                );
            } else {
                assert!(
                    if vs_zero == Ordering::Less {
                        pa < ZERO_NUM_PREFIX
                    } else {
                        pa > ZERO_NUM_PREFIX
                    },
                    "{:?} ({vs_zero:?}) prefix {pa:016x} vs zero {ZERO_NUM_PREFIX:016x}",
                    String::from_utf8_lossy(a)
                );
            }
        }
        for a in &lines {
            for b in &lines {
                let pa = num_prefix(a, b'.');
                let pb = num_prefix(b, b'.');
                let nc = numcompare(a, b, Numeric::C);
                if pa != pb {
                    assert_eq!(
                        pa.cmp(&pb),
                        nc,
                        "prefix {:?} vs {:?} ({pa:016x} vs {pb:016x}) says {:?}, numcompare {:?}",
                        String::from_utf8_lossy(a),
                        String::from_utf8_lossy(b),
                        pa.cmp(&pb),
                        nc
                    );
                }
            }
        }
    }

    #[test]
    fn human_order() {
        let h = |a: &str, b: &str| human_numcompare(a.as_bytes(), b.as_bytes(), Numeric::C);
        assert_eq!(h("2K", "1M"), Ordering::Less);
        assert_eq!(h("1023", "1K"), Ordering::Less);
        assert_eq!(h("-1G", "-1K"), Ordering::Less);
        assert_eq!(h("0K", "1"), Ordering::Less);
        assert_eq!(h("1.5K", "1K"), Ordering::Greater);
        assert_eq!(h("1k", "1K"), Ordering::Equal);
        assert_eq!(h("1Q", "1R"), Ordering::Greater);
    }

    #[test]
    fn months() {
        assert_eq!(month(b"  jan"), 1);
        assert_eq!(month(b"December"), 12);
        assert_eq!(month(b"ja"), 0);
        assert_eq!(month_len(b" feb 2"), (2, 4));
    }

    #[test]
    fn whole_sorts() {
        assert_eq!(sorted(&[], &["b", "a", "B"]), ["B", "a", "b"]);
        assert_eq!(sorted(&["-f"], &["b", "a", "B"]), ["a", "B", "b"]);
        assert_eq!(sorted(&["-r"], &["a", "c", "b"]), ["c", "b", "a"]);
        assert_eq!(
            sorted(&["-n"], &["10", "9", "x", "-1"]),
            ["-1", "x", "9", "10"]
        );
        assert_eq!(sorted(&["-k2"], &["a 2", "b 1"]), ["b 1", "a 2"]);
        assert_eq!(
            sorted(&["-s", "-k1,1"], &["b 2", "a 9", "b 1"]),
            ["a 9", "b 2", "b 1"]
        );
        assert_eq!(sorted(&["-d"], &["a-c", "ab"]), ["ab", "a-c"]);
        assert_eq!(sorted(&["-M"], &["mar", "x", "JAN"]), ["x", "JAN", "mar"]);
        assert_eq!(
            sorted(&["-V"], &["a10", "a9", "a1.2"]),
            ["a1.2", "a9", "a10"]
        );
        assert_eq!(
            sorted(&["-g"], &["1e2", "nan", "abc", "-inf"]),
            ["abc", "nan", "-inf", "1e2"]
        );
        assert_eq!(sorted(&["-h"], &["1G", "2K", "3"]), ["3", "2K", "1G"]);
        assert_eq!(
            sorted(&["-k1,1r", "-k2,2n"], &["a 2", "a 1", "b 0"]),
            ["b 0", "a 1", "a 2"]
        );
        assert_eq!(sorted(&["-i"], &["\u{1}b", "a"]), ["a", "\u{1}b"]);
        assert_eq!(sorted(&["-fd", "-k1,1"], &["B-x", "a"]), ["a", "B-x"]);
        assert_eq!(sorted(&["-bk2,2"], &["x   b", "y a"]), ["y a", "x   b"]);
    }

    #[test]
    fn random_groups_equal_keys() {
        let mut m = Md5::new();
        m.update(b"0123456789abcdef");
        let c = Cmp::new(
            &p(&["-R"]).unwrap(),
            Collation::bytes(),
            false,
            Numeric::C,
            Some(m),
        );
        assert_eq!(c.compare(b"x", b"x"), Ordering::Equal);
        assert_ne!(c.compare(b"x", b"y"), Ordering::Equal);
        assert_eq!(c.compare(b"x", b"y"), c.compare(b"y", b"x").reverse());
    }

    #[test]
    fn locales() {
        assert_eq!(Numeric::for_locale("C.UTF-8"), Numeric::C);
        assert_eq!(Numeric::for_locale("de_DE.UTF-8").decimal_point, b',');
        assert!(is_hard("C.UTF-8") && !is_hard("C") && !is_hard("POSIX"));
        let env = |k: &str| (k == "LANG").then(|| "en_US.UTF-8".to_string());
        assert_eq!(locale_of(&env, "LC_COLLATE"), "en_US.UTF-8");
        assert_eq!(locale_of(&|_: &str| None, "LC_COLLATE"), "C");
        assert!(plausible_locale("en_US.UTF-8") && plausible_locale("de_DE@euro"));
        assert!(plausible_locale("C.utf8") && !plausible_locale("not-valid-locale"));
        let bad = |_: &str| Some("not-valid-locale".to_string());
        assert_eq!(effective_locale(&bad, "LC_COLLATE"), "C");
    }
}
