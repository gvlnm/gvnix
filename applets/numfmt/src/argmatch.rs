//! `argmatch(3)` — GNU's option-value matcher, ported from
//! `/tmp/cu94/coreutils-9.4/lib/argmatch.c` (coreutils 9.4).
//!
//! numfmt resolves `--from`, `--to`, `--round` and `--invalid` through `XARGMATCH`, which
//! is `__xargmatch_internal` → [`argmatch`] with `allow_abbreviation = true`.  The rules
//! (argmatch.c:78) are:
//!
//! * an **exact** match returns immediately (so `--to=iec` wins even though `iec` is also a
//!   prefix of `iec-i`);
//! * otherwise the first candidate the value is a prefix of is remembered, and a *second*
//!   distinct such candidate makes it **ambiguous** (`-2`);
//! * no candidate → **invalid** (`-1`).
//!
//! An empty value is a prefix of every candidate, so `--to=` is ambiguous, not invalid
//! (measured).  numfmt's candidate lists hold distinct values, so the synonym
//! disambiguation gnulib does with `vallist` never fires here and is not ported.
//!
//! The failure message is GNU's: `argmatch_invalid` (argmatch.c:139) plus `argmatch_valid`
//! (argmatch.c:165), quoted with `ARGMATCH_QUOTING_STYLE = locale_quoting_style`, i.e.
//! `‘…'` (U+2018/U+2019) in a UTF-8 locale — byte-verified against the reference image.
//! The trailing `Try 'numfmt --help'` line comes from `ARGMATCH_DIE` → `usage (EXIT_FAILURE)`
//! and is the framework's hint (`UsageError::hint`), so it is *not* part of the message.

use gvnix_applet_api::{QuoteStyle, quote_name};
use std::ffi::OsStr;

/// GNU's `quote()` of a byte string (locale quoting: `‘…'` in UTF-8, `'…'` in C).
pub fn quote_bytes(b: &[u8]) -> String {
    quote_name(&crate::platform::os_from_bytes(b), QuoteStyle::Locale)
}

/// GNU's `quote()` of a `&str`.
pub fn quote(s: &str) -> String {
    quote_name(OsStr::new(s), QuoteStyle::Locale)
}

/// The two failures [`argmatch`] reports; `Invalid` is gnulib's `-1`, `Ambiguous` its `-2`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Invalid,
    Ambiguous,
}

/// The core of `argmatch` (argmatch.c:78): exact match wins, then a unique prefix, else
/// [`Kind::Invalid`] / [`Kind::Ambiguous`].
pub fn argmatch(value: &[u8], candidates: &[&str]) -> Result<usize, Kind> {
    let arglen = value.len();
    let mut matchind: Option<usize> = None;
    let mut ambiguous = false;
    for (i, cand) in candidates.iter().enumerate() {
        let cb = cand.as_bytes();
        if cb.len() >= arglen && cb[..arglen] == *value {
            if cb.len() == arglen {
                // Exact match: return at once, before any later prefix is considered.
                return Ok(i);
            } else if matchind.is_none() {
                matchind = Some(i);
            } else {
                // A second, distinct candidate: gnulib would compare `vallist`s, which are
                // all distinct here, so this is a real ambiguity.
                ambiguous = true;
            }
        }
    }
    if ambiguous {
        Err(Kind::Ambiguous)
    } else {
        matchind.map(Ok).unwrap_or(Err(Kind::Invalid))
    }
}

/// `XARGMATCH` (argmatch.h:111) minus the exit: the matched index, or the full multi-line
/// diagnostic `argmatch_invalid` + `argmatch_valid` would print (without the `numfmt: `
/// program prefix the framework adds, and without the `Try` hint line).
pub fn xargmatch(context: &str, value: &[u8], candidates: &[&str]) -> Result<usize, String> {
    match argmatch(value, candidates) {
        Ok(i) => Ok(i),
        Err(kind) => {
            let word = match kind {
                Kind::Invalid => "invalid",
                Kind::Ambiguous => "ambiguous",
            };
            // error (0, 0, format, quotearg_n_style (0, ARGMATCH_QUOTING_STYLE, value),
            //        quote_n (1, context));
            let mut m = format!(
                "{} argument {} for {}\n",
                word,
                quote_bytes(value),
                quote(context)
            );
            // argmatch_valid: "Valid arguments are:" then "\n  - %s" per candidate.
            m.push_str("Valid arguments are:");
            for c in candidates {
                m.push_str("\n  - ");
                m.push_str(&quote(c));
            }
            Err(m)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TO: &[&str] = &["none", "si", "iec", "iec-i"];
    const FROM: &[&str] = &["none", "auto", "si", "iec", "iec-i"];

    #[test]
    fn exact_wins_over_prefix() {
        assert_eq!(argmatch(b"iec", TO), Ok(2)); // "iec" is exact, also a prefix of "iec-i"
        assert_eq!(argmatch(b"si", TO), Ok(1));
    }

    #[test]
    fn unique_prefix() {
        assert_eq!(argmatch(b"s", TO), Ok(1)); // only "si"
        assert_eq!(argmatch(b"ie", TO), Err(Kind::Ambiguous)); // iec, iec-i
    }

    #[test]
    fn empty_is_ambiguous() {
        assert_eq!(argmatch(b"", TO), Err(Kind::Ambiguous));
        assert_eq!(argmatch(b"", FROM), Err(Kind::Ambiguous));
    }

    #[test]
    fn no_match_is_invalid() {
        assert_eq!(argmatch(b"bogus", TO), Err(Kind::Invalid));
        assert_eq!(argmatch(b"auto", TO), Err(Kind::Invalid)); // "auto" is only in --from
    }

    #[test]
    fn from_has_auto_to_does_not() {
        assert_eq!(argmatch(b"a", FROM), Ok(1)); // "auto"
        assert_eq!(argmatch(b"i", FROM), Err(Kind::Ambiguous));
    }

    #[test]
    fn invalid_message_shape() {
        let e = xargmatch("--to", b"bogus", TO).unwrap_err();
        assert!(e.starts_with("invalid argument "));
        assert!(e.contains("for "));
        assert!(e.contains("Valid arguments are:\n  - "));
        // The quotes are the locale style; in a UTF-8 test locale that is U+2018/U+2019.
        assert!(e.contains("‘") || e.contains("'"));
    }

    #[test]
    fn ambiguous_message_shape() {
        let e = xargmatch("--to", b"i", TO).unwrap_err();
        assert!(e.starts_with("ambiguous argument "));
    }
}
