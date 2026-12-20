// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.
// (uutils/coreutils is MIT; 08 §1.1 — copies keep this header and a `// upstream:`
// marker. The GNU-derived grammar is in `src/parser.rs`, GPL-3.0-or-later, 08 §2.)

// upstream: vendor/uutils-coreutils/src/uu/test/src/test.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`Integer`): the arbitrary-precision integer comparison — digits by magnitude then bytewise, sign first, leading zeros and `-0` normalised. Same result as GNU's `strintcmp` (`lib/strnumcmp.c`) on every input `find_int` admits.

use std::cmp::Ordering;

#[derive(Clone)]
struct Integer<'a> {
    negative: bool,
    /// The digits without leading zeros. Empty when the value is zero.
    digits: &'a [u8],
}

impl<'a> Integer<'a> {
    /// GNU's `strintcmp` over two operands: a value side is its `find_int`-validated
    /// text, a `-l` side is GNU's `umaxtostr(strlen(...))` (run.rs formats it).
    /// // gvnix: an operand that fails to parse falls back to zero instead of the
    /// upstream `.expect("find_int validated it")` — find_int ran at parse time, so
    /// this cannot happen on the run path, and the G2 lint forbids panic paths
    /// outside tests. The fallback never changes an answer GNU would give.
    pub fn cmp(a: &'a [u8], b: &'a [u8]) -> Ordering {
        // zero, as `"0"` parses: not negative, no digits
        let zero = Integer {
            negative: false,
            digits: &[],
        };
        Integer::parse(a)
            .unwrap_or_else(|| zero.clone())
            .cmp(&Integer::parse(b).unwrap_or_else(|| zero.clone()))
    }

    /// Parse an operand of the form `[+-]?[0-9]+`, surrounded by optional whitespace,
    /// returning `None` when it has any other shape.
    fn parse(value: &'a [u8]) -> Option<Self> {
        // `find_int` validated the whole operand (leading blanks, sign, digits,
        // trailing blanks); GNU hands `strintcmp` the digits with any trailing blanks
        // still on, so mirror that shape here. // gvnix: whitespace skip, upstream
        // assumed find_int had cut the blanks.
        let mut value = value;
        while value.first().is_some_and(u8::is_ascii_whitespace) {
            value = &value[1..];
        }
        let (negative, digits) = match *value.first()? {
            b'-' => (true, &value[1..]),
            b'+' => (false, &value[1..]),
            _ => (false, value),
        };
        let mut end = digits.len();
        while end > 0 && digits[end - 1].is_ascii_whitespace() {
            end -= 1;
        }
        let digits = &digits[..end];
        if digits.is_empty() || !digits.iter().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let digits = skip_leading_zeros(digits);
        // Zero is neither positive nor negative, so `-0` compares equal to `0`.
        Some(Self {
            negative: negative && !digits.is_empty(),
            digits,
        })
    }
}

fn skip_leading_zeros(mut d: &[u8]) -> &[u8] {
    while d.first() == Some(&b'0') {
        d = &d[1..];
    }
    d
}

impl Ord for Integer<'_> {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self.negative, other.negative) {
            (false, true) => Ordering::Greater,
            (true, false) => Ordering::Less,
            (negative, _) => {
                // Leading zeros are already gone, so the longer run of digits is the
                // larger magnitude and equal-length runs order bytewise.
                let magnitude = self
                    .digits
                    .len()
                    .cmp(&other.digits.len())
                    .then_with(|| self.digits.cmp(other.digits));
                if negative {
                    magnitude.reverse()
                } else {
                    magnitude
                }
            }
        }
    }
}

impl PartialOrd for Integer<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Integer<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Integer<'_> {}

/// GNU's `strintcmp` over two integer operands (a value side is its
/// `find_int`-validated text; a `-l` side is GNU's `umaxtostr(strlen(...))`).
pub fn int_cmp(a: &[u8], b: &[u8]) -> Ordering {
    Integer::cmp(a, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integers_compare_as_gnus_strintcmp() {
        let c = |a: &str, b: &str| Integer::cmp(a.as_bytes(), b.as_bytes());
        assert_eq!(c("3", "3"), Ordering::Equal);
        assert_eq!(c("007", "7"), Ordering::Equal);
        assert_eq!(c("-0", "0"), Ordering::Equal);
        assert_eq!(c("99999999999999999999", "1"), Ordering::Greater);
        assert_eq!(c("-3", "2"), Ordering::Less);
        assert_eq!(c("+3", "3"), Ordering::Equal);
        assert_eq!(c("10", "9"), Ordering::Greater);
    }
}
