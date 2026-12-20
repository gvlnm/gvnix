// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

// Field-delimiter matchers.
// upstream: src/uu/cut/src/matcher.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`Matcher`, `ExactMatcher`) copied verbatim. Left out: `MbExactMatcher` and
// `WhitespaceMatcher` — the first matches a delimiter that is a whole multi-byte
// character, the second the `-w` delimiter. GNU coreutils 9.4 in the pinned reference
// environment rejects a delimiter that is not one byte (`-d é` and `-d <0xAD>` both give
// "the delimiter must be a single character", measured), and `-w`/`-F` are not GNU
// options; `args::parse` refuses anything but a single byte, so an `ExactMatcher` over
// that byte is all that is needed.

use gvnix_applet_api::prelude::memchr::memchr;

// Find the next matching byte sequence positions
// Return (first, last) where haystack[first..last] corresponds to the matched pattern
// upstream: src/uu/cut/src/matcher.rs (`Matcher`)
pub trait Matcher {
    fn next_match(&self, haystack: &[u8]) -> Option<(usize, usize)>;
}

// Matches for the exact byte sequence pattern
// upstream: src/uu/cut/src/matcher.rs (`ExactMatcher`)
pub struct ExactMatcher<'a> {
    needle: &'a [u8],
}

impl<'a> ExactMatcher<'a> {
    pub fn new(needle: &'a [u8]) -> Self {
        assert!(!needle.is_empty());
        Self { needle }
    }
}

impl Matcher for ExactMatcher<'_> {
    fn next_match(&self, haystack: &[u8]) -> Option<(usize, usize)> {
        let mut pos = 0usize;
        loop {
            let match_idx = memchr(self.needle[0], &haystack[pos..])?;
            let match_idx = match_idx + pos; // account for starting from pos

            if self.needle.len() == 1 || haystack[match_idx + 1..].starts_with(&self.needle[1..]) {
                return Some((match_idx, match_idx + self.needle.len()));
            }

            pos = match_idx + 1;
        }
    }
}

// A delimiter of one blank (upstream's `WhitespaceMatcher`, for its `-w` option) is not
// copied: GNU has no `-w`, and `args::parse` refuses it.

#[cfg(test)]
mod matcher_tests {
    // upstream: src/uu/cut/src/matcher.rs (`matcher_tests`), the `ExactMatcher`
    // tests verbatim; the `WhitespaceMatcher` ones are dropped with the matcher.
    use super::*;

    #[test]
    fn test_exact_matcher_single_byte() {
        let matcher = ExactMatcher::new(":".as_bytes());
        // spell-checker:disable
        assert_eq!(matcher.next_match("".as_bytes()), None);
        assert_eq!(matcher.next_match(":".as_bytes()), Some((0, 1)));
        assert_eq!(matcher.next_match(":abcxyz".as_bytes()), Some((0, 1)));
        assert_eq!(matcher.next_match("abc:xyz".as_bytes()), Some((3, 4)));
        assert_eq!(matcher.next_match("abcxyz:".as_bytes()), Some((6, 7)));
        assert_eq!(matcher.next_match("abcxyz".as_bytes()), None);
        // spell-checker:enable
    }

    #[test]
    fn test_exact_matcher_multi_bytes() {
        // gvnix: a multi-byte needle only happens upstream (GNU rejects a
        // delimiter of more than one byte), so this pins the copied code itself.
        let matcher = ExactMatcher::new("<>".as_bytes());
        // spell-checker:disable
        assert_eq!(matcher.next_match("".as_bytes()), None);
        assert_eq!(matcher.next_match("<>".as_bytes()), Some((0, 2)));
        assert_eq!(matcher.next_match("<>abcxyz".as_bytes()), Some((0, 2)));
        assert_eq!(matcher.next_match("abc<>xyz".as_bytes()), Some((3, 5)));
        assert_eq!(matcher.next_match("abcxyz<>".as_bytes()), Some((6, 8)));
        assert_eq!(matcher.next_match("abcxyz".as_bytes()), None);
        // spell-checker:enable
    }
}
