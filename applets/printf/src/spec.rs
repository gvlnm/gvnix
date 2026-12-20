//! The conversion-specification grammar of GNU 9.4 `printf`.
//!
//! Fresh code, written against coreutils 9.4 `src/printf.c:486-658` (`print_formatted`'s
//! `%` branch) and checked case by case with `cargo xtask gnu-run`. Upstream's parser
//! (`vendor/uutils-coreutils/src/uucore/src/lib/features/format/spec.rs`) is not used: it
//! accepts `%1$` positional specifications, which GNU 9.4 answers
//! `%1$: invalid conversion specification`, and it models width and precision as `usize`
//! where GNU hands them to glibc as `int`. See UPSTREAM.md.

/// The flag characters of a conversion specification.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flags {
    pub minus: bool,
    pub plus: bool,
    pub space: bool,
    pub hash: bool,
    pub zero: bool,
    /// `'` and glibc's `I`: locale digit grouping. In the C.UTF-8 locale every test runs
    /// in it changes no output, but it does make some conversions invalid, exactly as
    /// GNU's `ok[]` table says.
    pub group: bool,
}

/// A width or precision as written in the format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    /// A number written in the format. glibc reads it into an `int` and saturates; past
    /// the size one directive can hold the run fails the same way, so the value is kept
    /// saturated rather than truncated.
    Fixed(i64),
    /// `*`: the value comes from the next argument.
    Star,
}

impl FieldKind {
    pub fn kind(&self) -> FieldKind {
        *self
    }

    pub fn value(&self) -> Option<i64> {
        match self {
            FieldKind::Fixed(v) => Some(*v),
            FieldKind::Star => None,
        }
    }
}

/// A conversion specification as written, before `*` values are resolved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawSpec {
    pub flags: Flags,
    pub width: Option<FieldKind>,
    pub precision: Option<FieldKind>,
    /// A `.` was seen, even if its value came out negative or empty: GNU's `.` clears
    /// `ok['c']`, which is what makes `%.c` an invalid directive.
    pub have_precision: bool,
    /// The conversion character, or 0 when the format ends inside the directive.
    pub conv: u8,
    /// The directive text, `%` through the conversion character, which GNU echoes in its
    /// `invalid conversion specification` message.
    pub text: Vec<u8>,
    /// One past the conversion character, where the rest of the format resumes.
    pub end: usize,
}

/// The conversions GNU's `ok[]` table allows (src/printf.c:538-540).
fn ok_table() -> [bool; 256] {
    let mut ok = [false; 256];
    for c in b"aAcdeEfFgGiosuXx" {
        ok[usize::from(*c)] = true;
    }
    ok
}

/// Whether GNU's `ok[]` table still allows `conv` after these flags (src/printf.c:542-562).
/// `%%`, `%b` and `%q` are taken before the flags are read, so any flag makes them
/// invalid; so does anything absent from the table, `%n` included.
pub fn allowed(have_precision: bool, flags: Flags, conv: u8) -> bool {
    let mut ok = ok_table();
    if flags.group {
        for c in b"aAcEeXxos" {
            ok[usize::from(*c)] = false;
        }
    }
    if flags.hash {
        for c in b"cdisu" {
            ok[usize::from(*c)] = false;
        }
    }
    if flags.zero {
        for c in b"cs" {
            ok[usize::from(*c)] = false;
        }
    }
    if have_precision {
        ok[b'c' as usize] = false;
    }
    ok[usize::from(conv)]
}

/// Reads a conversion specification starting at `at`, the index just after the `%`.
///
/// The recorded `text` runs from `%` through the conversion character exactly as GNU's
/// `direc_start` through `f` does, so an error repeats the directive GNU would.
pub fn scan(format: &[u8], at: usize) -> RawSpec {
    debug_assert!(at > 0 && format[at - 1] == b'%');
    let mut s = RawSpec {
        flags: Flags::default(),
        width: None,
        precision: None,
        have_precision: false,
        conv: 0,
        text: b"%".to_vec(),
        end: at,
    };
    let mut i = at;
    loop {
        let Some(&c) = format.get(i) else {
            s.end = i;
            return s;
        };
        match c {
            b'\'' | b'I' => s.flags.group = true,
            b'-' => s.flags.minus = true,
            b'+' => s.flags.plus = true,
            b' ' => s.flags.space = true,
            b'#' => s.flags.hash = true,
            b'0' => s.flags.zero = true,
            _ => break,
        }
        s.text.push(c);
        i += 1;
    }
    if format.get(i) == Some(&b'*') {
        s.width = Some(FieldKind::Star);
        s.text.push(b'*');
        i += 1;
    } else {
        let mut v: i64 = 0;
        let mut any = false;
        while let Some(&c) = format.get(i) {
            if !c.is_ascii_digit() {
                break;
            }
            any = true;
            // glibc would saturate this at INT_MAX; anything that large is past the size a
            // single directive can produce anyway (see numfmt::MAX_FIELD).
            if v < i64::MAX / 16 {
                v = v * 10 + i64::from(c - b'0');
            }
            s.text.push(c);
            i += 1;
        }
        if any {
            s.width = Some(FieldKind::Fixed(v));
        }
    }
    if format.get(i) == Some(&b'.') {
        s.text.push(b'.');
        i += 1;
        s.have_precision = true;
        if format.get(i) == Some(&b'*') {
            s.precision = Some(FieldKind::Star);
            s.text.push(b'*');
            i += 1;
        } else {
            let mut v: i64 = 0;
            let mut any = false;
            while let Some(&c) = format.get(i) {
                if !c.is_ascii_digit() {
                    break;
                }
                any = true;
                if v < i64::MAX / 16 {
                    v = v * 10 + i64::from(c - b'0');
                }
                s.text.push(c);
                i += 1;
            }
            // `.` with no digits is a precision of zero, as in C
            s.precision = Some(FieldKind::Fixed(if any { v } else { 0 }));
        }
    }
    // length modifiers: GNU skips them here and substitutes its own (`PRIdMAX`, `L`) when
    // it builds the directive for glibc, but they stay inside the directive's text.
    while let Some(&c) = format.get(i) {
        if !matches!(c, b'l' | b'L' | b'h' | b'j' | b't' | b'z') {
            break;
        }
        s.text.push(c);
        i += 1;
    }
    match format.get(i) {
        Some(&c) => {
            s.conv = c;
            s.text.push(c);
            s.end = i + 1;
        }
        None => s.end = i,
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(spec: &str) -> RawSpec {
        scan(spec.as_bytes(), 1)
    }

    #[test]
    fn plain_conversions() {
        for &c in b"acdeEfFgGiosuXx" {
            let spec = format!("%{}", c as char);
            let r = s(&spec);
            assert_eq!(r.conv, c, "{spec}");
            assert_eq!(r.text, spec.as_bytes());
            assert_eq!(r.flags, Flags::default());
            assert!(allowed(r.have_precision, r.flags, r.conv), "{spec}");
        }
    }

    #[test]
    fn flags_width_and_precision() {
        let r = s("%-+07.*3");
        assert!(r.flags.minus && r.flags.plus && r.flags.zero);
        assert_eq!(r.width, Some(FieldKind::Fixed(7)));
        assert_eq!(r.precision, Some(FieldKind::Star));
        assert_eq!(r.conv, b'3');
        assert_eq!(r.text, b"%-+07.*3");
        // a `*` ends the width: the digits after it are not a second width
        let r = s("%*5d");
        assert_eq!(r.width, Some(FieldKind::Star));
        assert_eq!(r.precision, None);
        assert_eq!(r.conv, b'5');
        assert_eq!(r.text, b"%*5");
    }

    #[test]
    fn length_modifiers_are_skipped_but_stay_in_the_text() {
        // the length modifiers are skipped, so the digits after them become the
        // conversion character and the directive ends there
        let r = s("%ll16x");
        assert_eq!(r.conv, b'1');
        assert_eq!(r.text, b"%ll1");
        assert_eq!(r.end, 4);
        let r = s("%hh%");
        assert_eq!(r.text, b"%hh%");
    }

    #[test]
    fn the_rejected_forms_match_gnu_s_table() {
        // every one of these is `…: invalid conversion specification` from GNU 9.4
        for spec in [
            "%#c", "%0c", "%0s", "%.2c", "%.c", "%'c", "%'s", "%n", "%1", "%7b",
        ] {
            let r = s(spec);
            assert!(
                !allowed(r.have_precision, r.flags, r.conv),
                "{spec} must be rejected"
            );
        }
        for spec in [
            "%#x", "%#o", "%'d", "%'u", "% d", "%-c", "%.2f", "%x", "%Lx",
        ] {
            let r = s(spec);
            assert!(
                allowed(r.have_precision, r.flags, r.conv),
                "{spec} must be allowed"
            );
        }
    }

    #[test]
    fn a_truncated_directive_ends_at_the_string() {
        for spec in ["%", "%-", "%.", "%5"] {
            let r = s(spec);
            assert_eq!(r.conv, 0, "{spec}");
            assert!(!allowed(r.have_precision, r.flags, r.conv), "{spec}");
        }
    }
}
