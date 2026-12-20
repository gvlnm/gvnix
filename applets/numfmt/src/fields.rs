//! `set_fields` — GNU's field-list parser, ported from
//! `/tmp/cu94/coreutils-9.4/src/set-fields.c` (coreutils 9.4).  numfmt calls it as
//! `set_fields (optarg, SETFLD_ALLOW_DASH)` (numfmt.c:1527), the only flag numfmt passes;
//! `SETFLD_COMPLEMENT` and `SETFLD_ERRMSG_USE_POS` (cut's wording) are not used, so only
//! the "field" wording appears.
//!
//! The grammar (set-fields.c:95): fieldstr is a list of numbers and ranges separated by
//! blanks or commas.  `n` is the single field `n`; `m-n` the range; `-n` is `1-n`; `n-` is
//! `n`..∞.  With `SETFLD_ALLOW_DASH` a lone `-` means every field (emulated as `1-`).
//! `n = 0` and `n >= UINTMAX_MAX` are errors, a decreasing range is an error, and the
//! result is a non-overlapping, increasing list.
//!
//! Every failure here is a `FATAL_ERROR` (set-fields.c:34): `error (0, 0, msg)` then
//! `usage (EXIT_FAILURE)`, i.e. `numfmt: msg` plus the `Try` line, exit 1 — so the caller
//! turns the returned `String` into a hinted `UsageError`.

use crate::argmatch::quote_bytes;
use crate::convert::field_is_blank;

/// The widest field number GNU accepts (exclusive): a value reaching it is "too large".
const MAX: u64 = u64::MAX;

/// Parse `fieldstr` into a sorted, non-overlapping list of inclusive ranges.
///
/// The caller's `include_field(field)` is "some range contains `field`"; because a range
/// reaching infinity is stored as `(n, MAX)` and no range can start at `MAX` (that is the
/// "too large" error), GNU's `(MAX, MAX)` sentinel — which `include_field` skips — is never
/// needed here and is not appended.
pub fn set_fields(fieldstr: &[u8]) -> Result<Vec<(u64, u64)>, String> {
    let s = fieldstr;
    let mut i = 0usize;

    let mut initial: u64 = 1;
    let mut value: u64 = 0;
    let mut lhs = false;
    let mut rhs = false;
    let mut dash = false;
    let mut in_digits = false;
    let mut num_start: Option<usize> = None;
    let mut ranges: Vec<(u64, u64)> = Vec::new();

    // Special case: "--field=-" means all fields, emulate "--field=1-" (set-fields.c:141).
    if s == b"-" {
        value = 1;
        lhs = true;
        dash = true;
        i = 1;
    }

    loop {
        let c = *s.get(i).unwrap_or(&0);
        if c == b'-' {
            // The C does not reset in_digits here; it is always false already, because the
            // only two transitions into a '-' are from a blank/comma/NUL (which clear it)
            // or from the start.  Kept explicit for fidelity.
            in_digits = false;
            if dash {
                return Err("invalid field range".into());
            }
            dash = true;
            i += 1;
            if lhs && value == 0 {
                return Err("fields are numbered from 1".into());
            }
            initial = if lhs { value } else { 1 };
            value = 0;
        } else if c == b',' || field_is_blank(c) || c == 0 {
            in_digits = false;
            if dash {
                dash = false;
                if !lhs && !rhs {
                    // SETFLD_ALLOW_DASH (the only flag numfmt passes): a lone "-" is emulated
                    // as "1-".  GNU's "invalid range with no endpoint: -" only fires without
                    // that flag, so it is unreachable here and not ported.
                    initial = 1;
                }
                if !rhs {
                    ranges.push((initial, MAX));
                } else {
                    if value < initial {
                        return Err("invalid decreasing range".into());
                    }
                    ranges.push((initial, value));
                }
                value = 0;
            } else {
                if value == 0 {
                    return Err("fields are numbered from 1".into());
                }
                ranges.push((value, value));
                value = 0;
            }
            if c == 0 {
                break;
            }
            i += 1;
            lhs = false;
            rhs = false;
        } else if c.is_ascii_digit() {
            if !in_digits || num_start.is_none() {
                num_start = Some(i);
            }
            in_digits = true;
            if dash {
                rhs = true;
            } else {
                lhs = true;
            }
            // DECIMAL_DIGIT_ACCUMULATE (with the same saturate-to-MAX behaviour).
            let digit = u64::from(c - b'0');
            if value <= MAX / 10 && value.saturating_mul(10) <= MAX - digit {
                value = value * 10 + digit;
            } else {
                value = MAX;
            }
            if value == MAX {
                let start = num_start.unwrap_or(i);
                let len = s[start..]
                    .iter()
                    .position(|&b| !b.is_ascii_digit())
                    .unwrap_or(s.len() - start);
                return Err(format!(
                    "field number {} is too large",
                    quote_bytes(&s[start..start + len])
                ));
            }
            i += 1;
        } else {
            // error (0, 0, _("invalid field value %s"), quote (fieldstr)); fieldstr points
            // at the offending byte, so the quote runs to the end of the string.
            return Err(format!("invalid field value {}", quote_bytes(&s[i..])));
        }
    }

    if ranges.is_empty() {
        return Err("missing list of fields".into());
    }

    // qsort by the low bound, then merge overlapping ranges (set-fields.c:196).
    ranges.sort_by_key(|r| r.0);
    let mut merged: Vec<(u64, u64)> = Vec::with_capacity(ranges.len());
    for r in ranges {
        if let Some(last) = merged.last_mut()
            && r.0 <= last.1
        {
            if r.1 > last.1 {
                last.1 = r.1;
            }
            continue;
        }
        merged.push(r);
    }
    Ok(merged)
}

/// `include_field` (numfmt.c:1338): is `field` inside any of the parsed ranges?
pub fn include_field(ranges: &[(u64, u64)], field: u64) -> bool {
    ranges.iter().any(|&(lo, hi)| lo <= field && hi >= field)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_and_list() {
        assert_eq!(set_fields(b"1").unwrap(), vec![(1, 1)]);
        assert_eq!(set_fields(b"1,3").unwrap(), vec![(1, 1), (3, 3)]);
        assert_eq!(set_fields(b"1-2,4").unwrap(), vec![(1, 2), (4, 4)]);
    }

    #[test]
    fn open_ended() {
        assert_eq!(set_fields(b"3-").unwrap(), vec![(3, MAX)]);
        assert_eq!(set_fields(b"-").unwrap(), vec![(1, MAX)]);
        assert_eq!(set_fields(b"-2").unwrap(), vec![(1, 2)]);
        assert_eq!(set_fields(b"1-").unwrap(), vec![(1, MAX)]);
    }

    #[test]
    fn merging() {
        assert_eq!(set_fields(b"1-3,2").unwrap(), vec![(1, 3)]);
        // Adjacent (non-overlapping) ranges are NOT merged: GNU merges only when
        // next.lo <= cur.hi (set-fields.c:277), and 3 > 2.
        assert_eq!(set_fields(b"1-2,3-4").unwrap(), vec![(1, 2), (3, 4)]);
        assert_eq!(
            set_fields(b"5,1-2,3-4").unwrap(),
            vec![(1, 2), (3, 4), (5, 5)]
        );
    }

    #[test]
    fn zero_is_error() {
        assert_eq!(set_fields(b"0").unwrap_err(), "fields are numbered from 1");
        assert!(set_fields(b"0-").is_err());
    }

    #[test]
    fn decreasing_range() {
        assert_eq!(set_fields(b"2-1").unwrap_err(), "invalid decreasing range");
    }

    #[test]
    fn invalid_value() {
        // quote() of the rest of the string from the offending byte.
        let e = set_fields(b"a").unwrap_err();
        assert!(e.starts_with("invalid field value "));
        assert!(set_fields(b"1\x0b2").is_err());
    }

    #[test]
    fn blank_separated() {
        assert_eq!(set_fields(b"1 2").unwrap(), vec![(1, 1), (2, 2)]);
        // "1<TAB>-<TAB>2": the tab after the '-' closes the open range as "1-", then "2"
        // is a second field; (1,MAX) swallows (2,2) on merge, so every field is selected.
        assert_eq!(set_fields(b"1\t-\t2").unwrap(), vec![(1, MAX)]);
    }

    #[test]
    fn include_field_ranges() {
        let r = set_fields(b"1-2,4").unwrap();
        assert!(include_field(&r, 1));
        assert!(include_field(&r, 2));
        assert!(!include_field(&r, 3));
        assert!(include_field(&r, 4));
        let all = set_fields(b"-").unwrap();
        assert!(include_field(&all, 1000));
    }
}
