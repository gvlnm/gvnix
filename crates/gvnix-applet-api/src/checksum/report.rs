// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

//! What `-c` reports (api-0.110: moved here from `sha256sum`), from upstream's `ChecksumVerbose` — the one piece of upstream's
//! check-mode logic that is identical to GNU 9.4 apart from a single line, so it is copied
//! rather than rewritten (08 §1.1 approach 2: same file, only the difference marked).
//!
//! // upstream: vendor/uutils-coreutils/src/uucore/src/lib/features/checksum/validate.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//!
//! Upstream's doc comments are kept; the four levels, their order and the three `over_*`
//! tests are verbatim. The one change is `can_display` for `CantOpen`, under "Upstream bugs
//! found" in UPSTREAM.md, measured with:
//!
//! ```text
//! $ printf '%s  nosuch.txt\n' <digest> > l ; sha256sum -c --status l; echo $?
//! (no output) 1
//! ```
//!
//! GNU prints the `FAILED open or read` line only `if (!status_only)` (`src/digest.c:1228`),
//! so with `--status` nothing at all goes to stdout; upstream's arm returns `true` for
//! `CantOpen` unconditionally (`validate.rs:215-221`).

use std::fmt::{self, Display, Formatter};

/// To what level should checksum validation print logging info.
///
/// The name is upstream's in the doc above; this applet calls it `Report` (the spec card's
/// word for what `-c` writes).
#[derive(Debug, PartialEq, Eq, PartialOrd, Clone, Copy, Default)]
pub enum CheckReport {
    Status,
    Quiet,
    #[default]
    Normal,
    Warning,
}

impl CheckReport {
    pub fn new(status: bool, quiet: bool, warn: bool) -> Self {
        use CheckReport::*;

        // Assume only one of the three booleans will be enabled at once.
        // This is ensured by clap's overriding arguments.
        // gvnix: they are ensured here instead, because `parse()` applies GNU's option loop
        // — each of the three options clears the other two where it appears
        // (`src/digest.c:1410-1433`), so exactly the last one of them is set.
        match (status, quiet, warn) {
            (true, _, _) => Status,
            (_, true, _) => Quiet,
            (_, _, true) => Warning,
            _ => Normal,
        }
    }

    #[inline]
    pub fn over_status(self) -> bool {
        self > Self::Status
    }

    #[inline]
    pub fn over_quiet(self) -> bool {
        self > Self::Quiet
    }

    #[inline]
    pub fn at_least_warning(self) -> bool {
        self >= Self::Warning
    }

    /// The outcome of checking one file, upstream's `FileChecksumResult`
    /// (`validate.rs:184-232`) reduced to what the text needs: `Display` below is GNU's
    /// wording for each, which is also what the `status` field of a row holds.
    pub fn shows(self, v: Verdict) -> bool {
        match v {
            Verdict::Ok => self.over_quiet(),
            Verdict::Failed => self.over_status(),
            // gvnix: fix — upstream has `true` here, so `--status` would print
            // `name: FAILED open or read`; GNU guards that print with `!status_only`
            // (`src/digest.c:1225-1234`). Measured: `sha256sum -c --status l` with a
            // missing `l`-named file writes nothing on stdout.
            Verdict::CantOpen => self.over_status(),
        }
    }
}

/// What became of one file a checksum line named.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Ok,
    Failed,
    CantOpen,
}

impl Display for Verdict {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ok => write!(f, "OK"),
            Self::Failed => write!(f, "FAILED"),
            Self::CantOpen => write!(f, "FAILED open or read"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Upstream's own table, from `validate.rs`: the four levels ordered, and the two
    /// reporting flags implying each other the way GNU's option loop leaves them.
    #[test]
    fn levels() {
        assert_eq!(CheckReport::new(true, false, false), CheckReport::Status);
        assert_eq!(CheckReport::new(false, true, false), CheckReport::Quiet);
        assert_eq!(CheckReport::new(false, false, true), CheckReport::Warning);
        assert_eq!(CheckReport::new(false, false, false), CheckReport::Normal);
        assert!(CheckReport::Warning > CheckReport::Normal);
        assert!(CheckReport::Normal > CheckReport::Quiet);
        assert!(CheckReport::Quiet > CheckReport::Status);
        assert!(!CheckReport::Status.over_status());
        assert!(CheckReport::Quiet.over_status());
        assert!(!CheckReport::Quiet.over_quiet());
        assert!(CheckReport::Normal.over_quiet());
        assert!(CheckReport::Warning.at_least_warning());
        assert!(!CheckReport::Normal.at_least_warning());
    }

    /// Which lines each level prints (GNU's `if (!status_only)` / `if (!quiet)`).
    #[test]
    fn what_each_level_shows() {
        for (r, ok, failed, cant) in [
            (CheckReport::Status, false, false, false),
            (CheckReport::Quiet, false, true, true),
            (CheckReport::Normal, true, true, true),
            (CheckReport::Warning, true, true, true),
        ] {
            assert_eq!(r.shows(Verdict::Ok), ok, "{r:?}");
            assert_eq!(r.shows(Verdict::Failed), failed, "{r:?}");
            assert_eq!(r.shows(Verdict::CantOpen), cant, "{r:?}");
        }
    }

    /// GNU's three words for a verdict, which are also the `status` field's values.
    #[test]
    fn verdict_text() {
        assert_eq!(Verdict::Ok.to_string(), "OK");
        assert_eq!(Verdict::Failed.to_string(), "FAILED");
        assert_eq!(Verdict::CantOpen.to_string(), "FAILED open or read");
    }
}
