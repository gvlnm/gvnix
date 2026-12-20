// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

//! The argument model of upstream `wc`: which counts are shown, when the total row is
//! printed, and the print width of the columns.
//!
//! The I/O of the original is taken out: `compute_number_width` is given the statuses the
//! run read (through `ctx.fs()`), the way GNU's `get_input_fstatus` reads them before it
//! prints anything. Where this copy answers differently from upstream and like the
//! reference, the difference is marked `// gvnix:` and listed in `UPSTREAM.md`.

use std::cmp::max;

/// Which counts the flags ask for (`Settings` in upstream `wc.rs`, without the fields that
/// belong to the arguments themselves).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Show {
    pub bytes: bool,
    pub chars: bool,
    pub lines: bool,
    pub words: bool,
    pub max_line_length: bool,
}

impl Show {
    // upstream: src/uu/wc/src/wc.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`number_enabled`)
    pub fn number_enabled(&self) -> u32 {
        [
            self.bytes,
            self.chars,
            self.lines,
            self.words,
            self.max_line_length,
        ]
        .into_iter()
        .map(u32::from)
        .sum()
    }

    /// None of `-c`, `-m`, `-l`, `-w`, `-L`: newline, word and byte counts
    /// (upstream `Settings::new`'s fallback, GNU's `if (! (print_lines || …))`).
    /// Whether the flags ask for a count that needs to know what the bytes *mean*: `-m`,
    /// `-w` and `-L` (GNU's `wc.c` reads bytes only, newlines only, or the full multibyte
    /// loop, and which of the three it takes is decided by exactly this).
    pub fn decodes(&self) -> bool {
        self.chars || self.words || self.max_line_length
    }

    pub fn or_default(self) -> Show {
        if self.number_enabled() > 0 {
            self
        } else {
            Show {
                bytes: true,
                lines: true,
                words: true,
                ..self
            }
        }
    }
}

// upstream: src/uu/wc/src/wc.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`TotalWhen`,
// without the `From<&str>` conversion: the argument is validated the way GNU's `XARGMATCH`
// validates it, in `args.rs`, so its message is GNU's)
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum TotalWhen {
    #[default]
    Auto,
    Always,
    Only,
    Never,
}

impl TotalWhen {
    // upstream: src/uu/wc/src/wc.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
    // (`is_total_row_visible`)
    pub fn is_row_visible(self, n_inputs: usize) -> bool {
        match self {
            Self::Auto => n_inputs > 1,
            Self::Always | Self::Only => true,
            Self::Never => false,
        }
    }

    /// Whether the per-input rows are printed at all (`total_mode != total_only`).
    pub fn shows_inputs(self) -> bool {
        self != Self::Only
    }
}

/// What one input's status says about the column width. `Unknown` is the case where
/// `stat`/`fstat` failed, which GNU does not count as a reason to widen anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputStatus {
    Unknown,
    NotRegular,
    Regular(u64),
}

/// The print width of every count column: GNU's `get_input_fstatus` and
/// `compute_number_width` together.
///
/// upstream: src/uu/wc/src/wc.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
/// (`compute_number_width`), with GNU's `wc.c` as the reference for the two cases where the
/// upstream copy differs — marked `// gvnix:` below — and its `MINIMUM_WIDTH` is 7.
pub fn compute_number_width(inputs: &[InputStatus], show: &Show, total: TotalWhen) -> usize {
    // `--total=only` never aligns anything (GNU: `number_width = 1`).
    if total == TotalWhen::Only {
        return 1;
    }
    // One count for one input needs no padding, and GNU does not even look at it then
    // (`get_input_fstatus`); with no input names at all — `--files0-from` over a stream —
    // the same applies.
    let n = inputs.len();
    if n == 0 || (n == 1 && show.number_enabled() == 1) {
        return 1;
    }
    let mut minimum = 1;
    let mut regular_total: u64 = 0;
    for st in inputs {
        // The run resolved `-` and the implicit standard input to the stage input's own
        // status before calling this, as GNU's `get_input_fstatus` does with `fstat`.
        match *st {
            InputStatus::Unknown => {}
            InputStatus::NotRegular => minimum = MINIMUM_WIDTH,
            InputStatus::Regular(size) => regular_total = regular_total.saturating_add(size),
        }
    }
    max(digits(regular_total), minimum)
}

/// The reference's minimum width once something unreadable-as-a-size is in the input.
pub const MINIMUM_WIDTH: usize = 7;

/// Digits of `n`, as GNU's `for (; 10 <= total; total /= 10) width++` counts them.
fn digits(n: u64) -> usize {
    let mut w = 1;
    let mut v = n;
    while v >= 10 {
        v /= 10;
        w += 1;
    }
    w
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // upstream: src/uu/wc/src/wc.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`Settings::default`)
    fn no_count_flag_means_newline_word_byte() {
        let d = Show::default().or_default();
        assert_eq!(
            d,
            Show {
                bytes: true,
                chars: false,
                lines: true,
                words: true,
                max_line_length: false,
            }
        );
        assert_eq!(
            Show {
                bytes: true,
                ..Show::default()
            }
            .or_default()
            .number_enabled(),
            1
        );
        assert_eq!(d.number_enabled(), 3);
    }

    #[test]
    fn which_total_rows_are_visible() {
        assert!(!TotalWhen::Auto.is_row_visible(1));
        assert!(TotalWhen::Auto.is_row_visible(2));
        assert!(TotalWhen::Always.is_row_visible(1));
        assert!(TotalWhen::Only.is_row_visible(0));
        assert!(!TotalWhen::Never.is_row_visible(9));
        assert!(!TotalWhen::Only.shows_inputs());
        assert!(TotalWhen::Never.shows_inputs());
    }

    #[test]
    fn column_width_follows_the_sizes_of_the_inputs() {
        let show = Show::default().or_default(); // three counts
        let one = Show {
            lines: true,
            ..Show::default()
        };
        // One input, one count: width 1, and no status is read.
        assert_eq!(compute_number_width(&[], &one, TotalWhen::Auto), 1);
        assert_eq!(
            compute_number_width(&[InputStatus::Regular(99)], &one, TotalWhen::Auto),
            1
        );
        // One input, three counts: the digits of its size.
        assert_eq!(
            compute_number_width(&[InputStatus::Regular(99)], &show, TotalWhen::Auto),
            2
        );
        assert_eq!(
            compute_number_width(
                &[InputStatus::Regular(99), InputStatus::Regular(100)],
                &show,
                TotalWhen::Auto
            ),
            3
        );
        // A directory, a FIFO, a device: 7, whatever the sizes say.
        assert_eq!(
            compute_number_width(
                &[InputStatus::Regular(1), InputStatus::NotRegular],
                &show,
                TotalWhen::Auto
            ),
            7
        );
        // A name that cannot be stat-ed counts for nothing (dangling symlink, measured).
        assert_eq!(
            compute_number_width(
                &[InputStatus::Unknown, InputStatus::Regular(65)],
                &show,
                TotalWhen::Auto
            ),
            2
        );
        // `wc` over a pipe: the implicit input is stdin, which is not a regular file…
        assert_eq!(
            compute_number_width(&[InputStatus::NotRegular], &show, TotalWhen::Auto),
            7
        );
        // …while a redirected file gives the digits of its size.
        assert_eq!(
            compute_number_width(&[InputStatus::Regular(10002)], &show, TotalWhen::Auto),
            5
        );
        // `--total=only` never pads.
        assert_eq!(
            compute_number_width(&[InputStatus::Regular(10002)], &show, TotalWhen::Only),
            1
        );
        // `--files0-from` over a stream: no names to stat.
        assert_eq!(compute_number_width(&[], &show, TotalWhen::Auto), 1);
    }

    #[test]
    fn digit_counts() {
        for (n, w) in [
            (0, 1),
            (1, 1),
            (9, 1),
            (10, 2),
            (99, 2),
            (100, 3),
            (u64::MAX, 20),
        ] {
            assert_eq!(digits(n), w, "{n}");
        }
    }
}
