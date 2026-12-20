// upstream: vendor/uutils-coreutils/src/uu/tsort/src/parser.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`for_each_token`, `is_delimiter`) — approach 2: adapted, not copied verbatim.
// "This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code." (MIT)
//
// Kept: the delimiter set, the raw-byte tokens (no UTF-8 assumption), `memchr3` for the
// search, the `pending` buffer that carries a token across buffer boundaries, and the
// buffer-walk itself (same variable names and same fast path for a token that lies whole
// inside one buffer).
//
// Changed: the shape of the loop. Upstream owns the reader (`R: BufRead` with `fill_buf`
// and `consume`); 04 §9 gives an applet its bytes from `StageIo` a chunk at a time, so the
// caller drives the buffers and this file only joins them up: `feed` is upstream's inner
// `while pos < buf.len()` walk, `finish` is its `if buf.is_empty()` tail. Splitting them is
// also what lets the caller tell GNU's `read error` from the end of the input.

use gvnix_applet_api::prelude::memchr::memchr3;

/// A token stream in the middle of a token: the bytes of the token that started in an
/// earlier buffer, empty when the last byte seen was a delimiter.
#[derive(Default)]
pub struct Tokens {
    pending: Vec<u8>,
}

impl Tokens {
    /// Upstream's `for_each_token` over one buffer: `f` gets every token that ends inside
    /// `buf`, in order. A token that reaches the end of `buf` is carried in `pending`.
    pub fn feed<F: FnMut(&[u8])>(&mut self, buf: &[u8], mut f: F) {
        let pending = &mut self.pending;
        let mut pos = 0;

        while pos < buf.len() {
            if pending.is_empty() {
                // Skip whitespace before the next token.
                while pos < buf.len() && is_delimiter(buf[pos]) {
                    pos += 1;
                }

                if pos == buf.len() {
                    break;
                }
            }

            if let Some(i) = memchr3(b' ', b'\t', b'\n', &buf[pos..]) {
                let end = pos + i;

                if pending.is_empty() {
                    // Fast path: token is entirely inside this buffer.
                    f(&buf[pos..end]);
                } else {
                    // Complete a token that started in an earlier buffer.
                    pending.extend_from_slice(&buf[pos..end]);
                    f(pending);
                    pending.clear();
                }

                pos = end + 1;
            } else {
                // Token continues into the next buffer.
                pending.extend_from_slice(&buf[pos..]);
                break;
            }
        }
    }

    /// The last token, when the input did not end with a delimiter (upstream's
    /// `if buf.is_empty() { if !pending.is_empty() { f(&pending) } }`). Always call this
    /// once the input is exhausted: an unterminated token is still a token, and it is what
    /// makes GNU's token count odd.
    pub fn finish<F: FnMut(&[u8])>(&mut self, mut f: F) {
        if !self.pending.is_empty() {
            f(&self.pending.clone());
            self.pending.clear();
        }
    }
}

/// GNU's `#define DELIM " \t\n"` (`src/tsort.c`): the only token separators. A carriage
/// return, a vertical tab or a form feed is part of a name.
#[inline]
fn is_delimiter(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n')
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tokens of `parts`, split into buffers at the given boundaries.
    fn tokens_in(parts: &[&[u8]]) -> Vec<Vec<u8>> {
        let mut t = Tokens::default();
        let mut out = Vec::new();
        for p in parts {
            t.feed(p, |tok| out.push(tok.to_vec()));
        }
        t.finish(|tok| out.push(tok.to_vec()));
        out
    }

    fn tokens(s: &[u8]) -> Vec<Vec<u8>> {
        tokens_in(&[s])
    }

    /// Pitfall 1 of the spec card: the separators are spaces, tabs and newlines only.
    #[test]
    fn the_three_delimiters() {
        assert_eq!(
            tokens(b"a\tb\n  c   d "),
            [b"a", b"b", b"c", b"d"]
                .iter()
                .map(|v| v.to_vec())
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn other_control_bytes_are_name_bytes() {
        assert_eq!(
            tokens(b"a\rb\x0bc\x0cd\x01e"),
            vec![b"a\rb\x0bc\x0cd\x01e".to_vec()]
        );
    }

    #[test]
    fn empty_and_delimiter_only_input_has_no_token() {
        assert!(tokens(b"").is_empty());
        assert!(tokens(b" \n\t  \n").is_empty());
    }

    #[test]
    fn an_unterminated_last_token_is_still_a_token() {
        assert_eq!(tokens(b"a b"), vec![b"a".to_vec(), b"b".to_vec()]);
        assert_eq!(tokens(b"a"), vec![b"a".to_vec()]);
    }

    /// NUL is an ordinary name byte here (GNU truncates the *name* at it later, in
    /// `search_item`; the splitter does not know about that).
    #[test]
    fn nul_is_a_token_byte() {
        assert_eq!(tokens(b"a\0b c\n"), vec![b"a\0b".to_vec(), b"c".to_vec()]);
    }

    /// Every split point of the same input gives the same tokens: `pending` carries a token
    /// across buffers, and a delimiter that lands on a boundary is not skipped twice.
    #[test]
    fn splitting_the_buffer_changes_nothing() {
        let input: Vec<u8> = b"  alpha\tbeta\n\ngam ma   delta eps\n\x20 ".to_vec();
        let want = tokens(&input);
        assert_eq!(
            want,
            vec![
                b"alpha".to_vec(),
                b"beta".to_vec(),
                b"gam".to_vec(),
                b"ma".to_vec(),
                b"delta".to_vec(),
                b"eps".to_vec()
            ]
        );
        for cut in 0..=input.len() {
            let got = tokens_in(&[&input[..cut], &input[cut..]]);
            assert_eq!(got, want, "cut at {cut}");
        }
        // byte by byte, the worst case for `pending`
        let bytewise: Vec<&[u8]> = input.chunks(1).collect();
        assert_eq!(tokens_in(&bytewise), want);
    }

    #[test]
    fn a_long_token_survives_many_buffers() {
        let mut input = b"x".to_vec();
        input.extend_from_slice(&[b'y'; 5000]);
        input.push(b' ');
        let parts: Vec<&[u8]> = input.chunks(7).collect();
        assert_eq!(
            tokens_in(&parts),
            vec![{
                let mut v = b"x".to_vec();
                v.extend_from_slice(&[b'y'; 5000]);
                v
            }]
        );
    }
}
