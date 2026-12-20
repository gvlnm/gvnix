//! GNU-compatible parsing and formatting helpers shared by applets
//! (`docs/04-linkage-contract.md` §4, "Shared parsing and formatting helpers").
//!
//! Every helper reproduces the behaviour of GNU coreutils 9.4, the version gvnix is compatible
//! with. Expected values in the unit tests were obtained by running the GNU tools on a host with
//! `LC_ALL=C.UTF-8 TZ=UTC`; the command is cited next to non-obvious cases.
//!
//! The helpers are pure: none reads the environment, the clock or the file system. The caller
//! passes "now", the umask, the time zone, and (for [`Files0From`]) the reader.
//!
//! Errors are deliberately generic ([`GnuParseError`]); applets add GNU's context, e.g.
//! `head: invalid number of bytes: ‘1x’`, and use the variant to pick GNU's exact wording.

mod calendar;
mod date;
mod escape;
mod files0;
mod mode;
pub mod posix_regex;
pub mod quotearg;
mod size;
mod strftime;
mod suffix;
mod tz;
mod tzfile;
mod tzrule;
pub mod wcwidth;

pub use date::{Timestamp, parse_gnu_date, parse_gnu_date_ts, parse_gnu_date_zoned};
pub use escape::{Decoded, EscapeDecoder, EscapeError, EscapeUnit, EscapeWarning, Piece};
pub use files0::{Files0Error, Files0From};
/// Lives in `gvnix-core` so `--emit 'fmt:{size|human}'` (gvnix-formats) prints the same.
pub use gvnix_core::human_size;
pub use mode::{GnuMode, parse_gnu_mode, parse_gnu_mode_bits};
pub use posix_regex::{Dialect, PosixMatch, PosixOptions, PosixRegex, PosixRegexError};
pub use quotearg::{Quoted, QuotingStyle, quote_listing, quotearg};
pub use size::{
    GnuCount, SIZE_SUFFIXES_DU, SIZE_SUFFIXES_HEAD, SIZE_SUFFIXES_SORT, Sign, parse_gnu_count,
    parse_gnu_size, parse_gnu_size_with,
};
pub use strftime::{format_gnu_time, format_gnu_time_ts};
pub use suffix::{SuffixAlphabet, SuffixError, SuffixGen, mktemp_suffix};
pub use tz::{CivilTime, Tz};
pub use wcwidth::{iswprint, mbswidth, wcwidth};

use std::fmt;

/// Why a GNU-style argument could not be parsed.
///
/// The messages are generic; applets wrap them in GNU's context. For instance GNU `head` prints
/// `invalid number of bytes: ‘1Z’: Value too large for defined data type` for
/// [`GnuParseError::Overflow`] and `invalid number of bytes: ‘1x’` for the other variants, while
/// GNU `du -B` distinguishes [`GnuParseError::InvalidSuffix`] (`invalid suffix in -B argument`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum GnuParseError {
    /// The text is malformed (empty, no digits, a stray sign, out-of-range fields, …).
    Invalid,
    /// A number was read but it is followed by an unknown or disallowed suffix
    /// (gnulib's `LONGINT_INVALID_SUFFIX_CHAR`).
    InvalidSuffix,
    /// The value does not fit (gnulib's `LONGINT_OVERFLOW`; GNU appends
    /// `Value too large for defined data type`).
    Overflow,
    /// GNU accepts this form but the gvnix pilot does not implement it yet
    /// (e.g. `next monday` for `date -d`). Applets map it to `UsageError::unsupported`.
    Unsupported,
}

impl fmt::Display for GnuParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            GnuParseError::Invalid => "invalid argument",
            GnuParseError::InvalidSuffix => "invalid suffix",
            GnuParseError::Overflow => "Value too large for defined data type",
            GnuParseError::Unsupported => "this form is not supported yet",
        })
    }
}

impl std::error::Error for GnuParseError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_display_and_trait() {
        assert_eq!(
            GnuParseError::Overflow.to_string(),
            "Value too large for defined data type"
        );
        assert_eq!(GnuParseError::Invalid.to_string(), "invalid argument");
        assert_eq!(GnuParseError::InvalidSuffix.to_string(), "invalid suffix");
        assert!(!GnuParseError::Unsupported.to_string().is_empty());
        let e: Box<dyn std::error::Error> = Box::new(GnuParseError::Invalid);
        assert_eq!(e.to_string(), "invalid argument");
    }
}
