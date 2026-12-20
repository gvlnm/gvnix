// Derived from GNU coreutils 9.4 src/numfmt.c, Copyright (C) Free Software
// Foundation, Inc., GPL-3.0-or-later.
//! `--from-unit` / `--to-unit` sizes — GNU's `unit_to_umax`, ported from
//! `/tmp/cu94/coreutils-9.4/src/numfmt.c:837` together with the gnulib `xstrtoumax`
//! (from `/tmp/xstrtol.c`, coreutils 9.4's `lib/xstrtol.c`) it calls.
//!
//! `unit_to_umax` rewrites the trailing letter so that `K` = 1000, `Ki` = 1024 and `KiB`
//! is invalid (numfmt.c:849):
//!
//! * a string ending in a digit is taken as-is;
//! * otherwise a trailing `i` preceded by a non-digit and a letter (`Ki`, `1Ki`) is dropped,
//!   leaving the 1024 base (`valid_suffixes = "KMGTPEZYRQ"`);
//! * any other trailing letter gets a `B` appended and the `0`-enabling suffix table
//!   (`zero_and_valid_suffixes = "0KMGTPEZYRQ"`), so `K` → `KB` is read as 1000¹.
//!
//! `xstrtoumax` is unsigned: leading whitespace is skipped, `-` is refused, `+` and digits
//! are accepted, and a bare suffix letter means the value 1 scaled by that letter.  A power
//! that overflows `uintmax_t` (u64) is `LONGINT_OVERFLOW`, which is why `Z`, `Y`, `Q`, `R`
//! (≥ 1000⁷) are refused while `E` (1000⁶ = 10¹⁸) is accepted — all byte-verified.
//!
//! `unit_to_umax` only distinguishes success from any failure (`s_err != LONGINT_OK ||
//! *end || n == 0`), so the individual gnulib error bits are collapsed into one `Err`.

use crate::argmatch::quote_bytes;
use crate::convert::suffix_power;

/// `isspace` in the C locale: the six ASCII whitespace bytes.
#[inline]
fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r')
}

/// gnulib `valid_suffixes` / `zero_and_valid_suffixes` (numfmt.c:228).
const VALID_SUFFIXES: &[u8] = b"KMGTPEZYRQ";
const ZERO_AND_VALID_SUFFIXES: &[u8] = b"0KMGTPEZYRQ";

/// `xstrtoumax` for the suffix subset `unit_to_umax` can produce: `Ok(value)` or `Err` for
/// any gnulib failure (invalid, overflow, bad suffix, trailing text).
fn xstrtol_u64(nptr: &[u8], valid_suffixes: &[u8]) -> Result<u64, ()> {
    // Unsigned: skip leading isspace, then a '-' is invalid (xstrtol.c:70).
    let mut q = nptr;
    while let Some((&c, rest)) = q.split_first() {
        if is_space(c) {
            q = rest;
        } else {
            break;
        }
    }
    if q.first() == Some(&b'-') {
        return Err(());
    }

    // strtol base 10: an optional '+' (the '-' was refused above), then digits.
    let mut i = 0;
    if q.first() == Some(&b'+') {
        i = 1;
    }
    let digits_start = i;
    let mut tmp: u64 = 0;
    let mut overflow = false;
    while i < q.len() && q[i].is_ascii_digit() {
        let d = u64::from(q[i] - b'0');
        if tmp <= u64::MAX / 10 && tmp.saturating_mul(10) <= u64::MAX - d {
            tmp = tmp * 10 + d;
        } else {
            overflow = true;
        }
        i += 1;
    }

    if i == digits_start {
        // No number: valid only if the first byte is a valid suffix letter, value 1.
        if !q.is_empty() && valid_suffixes.contains(&q[0]) {
            tmp = 1;
        } else {
            return Err(());
        }
    } else if overflow {
        return Err(()); // ERANGE → LONGINT_OVERFLOW
    }

    // unit_to_umax always passes a suffix table (never NULL "allow any"), so the suffix
    // branch always runs when anything is left.
    if i < q.len() {
        let c = q[i];
        if !valid_suffixes.contains(&c) {
            return Err(());
        }

        // The '0' suffix is a flag: an optional second letter changes the base (xstrtol.c:118).
        let mut xbase: u64 = 1024;
        let mut suffixes = 1usize;
        if valid_suffixes.contains(&b'0') {
            match q.get(i + 1) {
                Some(&b'i') => {
                    if q.get(i + 2) == Some(&b'B') {
                        suffixes += 2;
                    }
                }
                Some(&b'B') | Some(&b'D') => {
                    xbase = 1000;
                    suffixes += 1;
                }
                _ => {}
            }
        }

        // Only the upper-case SI/IEC letters reach here (the tables are upper-case only);
        // their power is numfmt's own `suffix_power` (K=1 … Q=10).
        let power = suffix_power(c);
        for _ in 0..power {
            tmp = tmp.checked_mul(xbase).ok_or(())?;
        }

        i += suffixes;
        if i < q.len() {
            return Err(()); // trailing text after the suffix
        }
    }

    Ok(tmp)
}

/// `unit_to_umax` (numfmt.c:837).  Returns the unit size, or the `invalid unit size: '…'`
/// message (quoted with the ORIGINAL string, as GNU does) on failure.
pub fn unit_to_umax(s: &[u8]) -> Result<u64, String> {
    let n_len = s.len();
    // The rewritten string, when the trailing letter forces one; `c_string` borrows it.
    let appended;
    let c_string: &[u8];
    let mut suffixes = VALID_SUFFIXES;

    // Adjust suffixes so K=1000, Ki=1024, KiB=invalid (numfmt.c:849).
    if n_len != 0 && !s[n_len - 1].is_ascii_digit() {
        if s[n_len - 1] == b'i' && 2 <= n_len && !s[n_len - 2].is_ascii_digit() {
            // "Ki" / "1Ki": drop the trailing 'i' (keep the 1024 base).
            c_string = &s[..n_len - 1];
        } else {
            // "K" / "5": append 'B' (the 1000 base via the '0' table).
            appended = [s, b"B"].concat();
            c_string = &appended;
            suffixes = ZERO_AND_VALID_SUFFIXES;
        }
    } else {
        c_string = s;
    }

    match xstrtol_u64(c_string, suffixes) {
        Ok(n) if n != 0 => Ok(n),
        _ => Err(format!("invalid unit size: {}", quote_bytes(s))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_numbers() {
        assert_eq!(unit_to_umax(b"5").unwrap(), 5);
        assert_eq!(unit_to_umax(b"1024").unwrap(), 1024);
        assert_eq!(unit_to_umax(b"+5").unwrap(), 5);
        assert_eq!(unit_to_umax(b" 5").unwrap(), 5);
    }

    #[test]
    fn si_suffixes() {
        assert_eq!(unit_to_umax(b"K").unwrap(), 1000);
        assert_eq!(unit_to_umax(b"M").unwrap(), 1_000_000);
        assert_eq!(unit_to_umax(b"G").unwrap(), 1_000_000_000);
        assert_eq!(unit_to_umax(b"E").unwrap(), 1_000_000_000_000_000_000);
        assert_eq!(unit_to_umax(b"1K").unwrap(), 1000);
        assert_eq!(unit_to_umax(b"1E").unwrap(), 1_000_000_000_000_000_000);
    }

    #[test]
    fn iec_suffixes() {
        assert_eq!(unit_to_umax(b"Ki").unwrap(), 1024);
        assert_eq!(unit_to_umax(b"Mi").unwrap(), 1_048_576);
        assert_eq!(unit_to_umax(b"Gi").unwrap(), 1 << 30);
        assert_eq!(unit_to_umax(b"Ei").unwrap(), 1 << 60);
        assert_eq!(unit_to_umax(b"1Ki").unwrap(), 1024);
    }

    #[test]
    fn overflow_suffixes_rejected() {
        assert!(unit_to_umax(b"Z").is_err());
        assert!(unit_to_umax(b"Y").is_err());
        assert!(unit_to_umax(b"Q").is_err());
        assert!(unit_to_umax(b"R").is_err());
        assert!(unit_to_umax(b"Zi").is_err());
    }

    #[test]
    fn invalid_forms() {
        assert!(unit_to_umax(b"KB").is_err());
        assert!(unit_to_umax(b"1KB").is_err());
        assert!(unit_to_umax(b"KiB").is_err());
        assert!(unit_to_umax(b"1MB").is_err());
        assert!(unit_to_umax(b"k").is_err());
        assert!(unit_to_umax(b"0").is_err());
        assert!(unit_to_umax(b"0K").is_err());
        assert!(unit_to_umax(b"-1").is_err());
        assert!(unit_to_umax(b"5x").is_err());
        assert!(unit_to_umax(b"").is_err());
        assert!(unit_to_umax(b"x").is_err());
        assert!(unit_to_umax(b"5 ").is_err());
    }

    #[test]
    fn message_quotes_original() {
        let e = unit_to_umax(b"KB").unwrap_err();
        assert!(e.contains("invalid unit size: "));
    }
}
