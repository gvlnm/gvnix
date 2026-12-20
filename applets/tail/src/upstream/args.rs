// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

//! `Mode`: what one run of `tail` was asked for.
//!
// upstream: src/uu/tail/src/args.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`FilterMode`, `Signum`, `FilterMode::from`, `parse_num`), adapted: the four cases are
// spelled out instead of a sign enum plus a delimiter (the delimiter is a `run` argument,
// and the `+`/`-` sign of the reference decides only `from_start` — `tail.c`
// `parse_options`: `if (*optarg == '+') from_start = true; else if (*optarg == '-')
// ++optarg;`, so a leading `-` means the same as nothing at all, measured:
// `tail -n -5 f` is the last five lines). The count is parsed by the prelude's
// `parse_gnu_count`, which is `xdectoumax` with the reference's suffix set — upstream's
// `parse_num`/`parse_signed_num_max` saturates instead of reporting GNU's error
// (UPSTREAM.md, "Upstream bugs found").

/// What to print of each operand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// The last N lines (`-n N`, the default with N = 10).
    LastLines(u64),
    /// The last N bytes (`-c N`).
    LastBytes(u64),
    /// Everything after skipping K lines (`-n +K+1`).
    FromStartLines(u64),
    /// Everything after skipping K bytes (`-c +K+1`).
    FromStartBytes(u64),
}

impl Default for Mode {
    /// `DEFAULT_N_LINES` in `tail.c`.
    fn default() -> Mode {
        Mode::LastLines(10)
    }
}

impl Mode {
    /// Applies `tail.c`'s `if (from_start) { if (n_units) --n_units; }`: `-n +0` and
    /// `-n +1` both skip nothing, `-n +2` skips one line. Called by `args::parse` once
    /// the count is known, so a `Mode` anywhere else already carries the skip count.
    pub fn adjusted(&self) -> Mode {
        match *self {
            Mode::FromStartLines(n) if n > 0 => Mode::FromStartLines(n - 1),
            Mode::FromStartBytes(n) if n > 0 => Mode::FromStartBytes(n - 1),
            m => m,
        }
    }

    /// `tail.c`: "Don't read anything if we'll never output anything"
    /// (`if (! n_units && ! forever && ! from_start) return EXIT_SUCCESS;`). Nothing
    /// follows in M2, so `forever` is never true here.
    pub fn prints_nothing(&self) -> bool {
        matches!(self, Mode::LastLines(0) | Mode::LastBytes(0))
    }

    /// The number of lines to skip at the start, as the same count `start_lines` would
    /// use, if this mode is a line-skip; `None` for the byte and "last N" forms.
    pub fn skip_lines(&self) -> Option<u64> {
        match *self {
            Mode::FromStartLines(k) => Some(k),
            _ => None,
        }
    }

    /// The number of bytes to skip at the start of a byte-skip.
    pub fn skip_bytes(&self) -> Option<u64> {
        match *self {
            Mode::FromStartBytes(k) => Some(k),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_start_counts_become_skips() {
        // `-n +1`/`-n +0` skip nothing; `-n +2` skips one line (`tail.c`'s `--n_units`).
        assert_eq!(Mode::FromStartLines(1).adjusted(), Mode::FromStartLines(0));
        assert_eq!(Mode::FromStartLines(0).adjusted(), Mode::FromStartLines(0));
        assert_eq!(Mode::FromStartLines(5).adjusted(), Mode::FromStartLines(4));
        assert_eq!(Mode::FromStartBytes(2).adjusted(), Mode::FromStartBytes(1));
        assert_eq!(Mode::LastLines(3).adjusted(), Mode::LastLines(3));
        assert_eq!(Mode::default(), Mode::LastLines(10));
    }

    #[test]
    fn zero_means_read_nothing() {
        assert!(Mode::LastLines(0).prints_nothing());
        assert!(Mode::LastBytes(0).prints_nothing());
        assert!(!Mode::FromStartLines(0).prints_nothing());
        assert!(!Mode::LastLines(1).prints_nothing());
    }
}
