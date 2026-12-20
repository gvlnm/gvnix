// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

use std::cmp::max;
use std::ops::{Add, AddAssign};

// upstream: src/uu/wc/src/word_count.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// gvnix: the counters are `u64`, not `usize`. `coreutils.wc@1` names them U64 (spec card §4),
// and `usize` is 32 bits on some of the §Platforms targets, where a 4 GiB file's byte count
// would overflow. GNU's counters are `uintmax_t`; `u64` is what it means there.
#[derive(Debug, Default, Copy, Clone, PartialEq, Eq)]
pub struct WordCount {
    pub bytes: u64,
    pub chars: u64,
    pub lines: u64,
    pub words: u64,
    pub max_line_length: u64,
}

// upstream: src/uu/wc/src/word_count.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// The total of several inputs: sums everywhere except the maximum line length, which is the
// maximum — exactly GNU's `max_line_length = MAX (max_line_length, linelength)`.
impl Add for WordCount {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self {
            bytes: self.bytes + other.bytes,
            chars: self.chars + other.chars,
            lines: self.lines + other.lines,
            words: self.words + other.words,
            max_line_length: max(self.max_line_length, other.max_line_length),
        }
    }
}

// upstream: src/uu/wc/src/word_count.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
impl AddAssign for WordCount {
    fn add_assign(&mut self, other: Self) {
        *self = *self + other;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // upstream: src/uu/wc/src/word_count.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
    #[test]
    fn adding_counts() {
        let a = WordCount {
            bytes: 1,
            chars: 2,
            lines: 3,
            words: 4,
            max_line_length: 5,
        };
        let b = WordCount {
            bytes: 10,
            chars: 20,
            lines: 30,
            words: 40,
            max_line_length: 2,
        };
        assert_eq!(
            a + b,
            WordCount {
                bytes: 11,
                chars: 22,
                lines: 33,
                words: 44,
                max_line_length: 5,
            }
        );
        let mut c = a;
        c += b;
        assert_eq!(c, a + b);
    }

    #[test]
    fn the_total_widens_the_line_length_only_up_to() {
        let mut t = WordCount::default();
        for len in [0u64, 7, 3] {
            t += WordCount {
                max_line_length: len,
                ..WordCount::default()
            };
        }
        assert_eq!(t.max_line_length, 7);
    }
}
