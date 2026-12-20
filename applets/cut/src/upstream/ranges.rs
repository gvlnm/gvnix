// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

// Range list items: `Range`, its merge, and its complement.
// upstream: src/uucore/src/lib/features/ranges.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`Range`, `Range::merge`, `complement`, `RangeError`, `RangeErrorKind`) copied verbatim.
// Left out: `Range::from_str`/`Range::parse`/`Range::from_list` (`cut` parses its own list
// so that the messages are mode-aware — see `super::cut`), `RangeError::render_option_value`
// and `Invalid` (uutils' `feat_diagnostics` caret output, which has no GNU equivalent), and
// `contain`/`any_overlaps`/`intersect`, which no in-scope flag uses.

use std::cmp::max;

/// A range of values
// upstream: src/uucore/src/lib/features/ranges.rs (`Range`)
// gvnix: `Clone`/`Copy` added — `args::CutArgs` holds a list of them, and
// `upstream::stream` reads one per range while holding the list mutably.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Range {
    /// The lower bound of the range
    pub low: usize,

    /// The upper bound of the range
    pub high: usize,
}

/// What is wrong with a range, so that a caller can label a caret.
// upstream: src/uucore/src/lib/features/ranges.rs (`RangeErrorKind`)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RangeErrorKind {
    /// A bound that is not a number at all.
    NotANumber,
    /// A bound of zero, where counting starts at one.
    ZeroBound,
    /// A bound too large to be used.
    TooLarge,
    /// A bare `-`, with a bound on neither side.
    NoEndpoint,
    /// A range that ends before it starts.
    Inverted,
}

/// A list of ranges that does not parse, and the part of it that is at fault.
///
/// The message is built here so that it reads exactly as it always has; `span`
/// and `kind` are what a caret needs on top of it.
// upstream: src/uucore/src/lib/features/ranges.rs (`RangeError`), without the
// `Display`/`Error` impls (gvnix reports the message through `UsageError`) and without the
// `span`, which only the caret rendering used. `kind` stays: `args::parse` uses it to tell
// a field *name* (`NotANumber` on structured input, spec card §1) from a broken number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RangeError {
    pub message: String,
    pub kind: RangeErrorKind,
}

/// Merge any overlapping ranges. Adjacent ranges are *NOT* merged.
///
/// Is guaranteed to return only disjoint ranges in a sorted order.
// upstream: src/uucore/src/lib/features/ranges.rs (`Range::merge`), free function because
// the `impl Range` block it sat in is not copied (see the note at the top).
pub fn merge(mut ranges: Vec<Range>) -> Vec<Range> {
    ranges.sort();

    // merge overlapping ranges
    for i in 0..ranges.len() {
        let j = i + 1;

        while j < ranges.len() && ranges[j].low <= ranges[i].high {
            let j_high = ranges.remove(j).high;
            ranges[i].high = max(ranges[i].high, j_high);
        }
    }
    ranges
}

/// Calculate the complement of the given ranges.
// upstream: src/uucore/src/lib/features/ranges.rs (`complement`)
pub fn complement(ranges: &[Range]) -> Vec<Range> {
    let mut prev_high = 0;
    let mut complements = Vec::with_capacity(ranges.len() + 1);

    for range in ranges {
        if range.low > prev_high + 1 {
            complements.push(Range {
                low: prev_high + 1,
                high: range.low - 1,
            });
        }
        prev_high = range.high;
    }

    if prev_high < usize::MAX - 1 {
        complements.push(Range {
            low: prev_high + 1,
            high: usize::MAX - 1,
        });
    }

    complements
}

#[cfg(test)]
mod test {
    // upstream: src/uucore/src/lib/features/ranges.rs (`mod test`: `merging`,
    // `complementing`) verbatim; `Range::merge` is the free function above.
    use super::{Range, complement, merge};

    fn m(a: Vec<Range>, b: &[Range]) {
        assert_eq!(merge(a), b);
    }

    fn r(low: usize, high: usize) -> Range {
        Range { low, high }
    }

    #[test]
    fn merging() {
        // Single element
        m(vec![r(1, 2)], &[r(1, 2)]);

        // Disjoint in wrong order
        m(vec![r(4, 5), r(1, 2)], &[r(1, 2), r(4, 5)]);

        // Two elements must be merged
        m(vec![r(1, 3), r(2, 4), r(6, 7)], &[r(1, 4), r(6, 7)]);

        // Two merges and a duplicate
        m(
            vec![r(1, 3), r(6, 7), r(2, 4), r(6, 7)],
            &[r(1, 4), r(6, 7)],
        );

        // One giant
        m(
            vec![
                r(110, 120),
                r(10, 20),
                r(100, 200),
                r(130, 140),
                r(150, 160),
            ],
            &[r(10, 20), r(100, 200)],
        );

        // Last one joins the previous two
        m(vec![r(10, 20), r(30, 40), r(20, 30)], &[r(10, 40)]);

        m(
            vec![r(10, 20), r(30, 40), r(50, 60), r(20, 30)],
            &[r(10, 40), r(50, 60)],
        );

        // Don't merge adjacent ranges
        m(vec![r(1, 3), r(4, 6)], &[r(1, 3), r(4, 6)]);
    }

    #[test]
    fn complementing() {
        // Simple
        assert_eq!(complement(&[r(3, 4)]), vec![r(1, 2), r(5, usize::MAX - 1)]);

        // With start
        assert_eq!(
            complement(&[r(1, 3), r(6, 10)]),
            vec![r(4, 5), r(11, usize::MAX - 1)]
        );

        // With end
        assert_eq!(
            complement(&[r(2, 4), r(6, usize::MAX - 1)]),
            vec![r(1, 1), r(5, 5)]
        );

        // With start and end
        assert_eq!(complement(&[r(1, 4), r(6, usize::MAX - 1)]), vec![r(5, 5)]);
    }
}
