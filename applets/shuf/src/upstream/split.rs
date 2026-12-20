// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

//! Splitting the bytes read from an input into lines, exactly as upstream does — which is
//! also how the reference counts them: `read_input` (shuf.c:257-290) appends the delimiter
//! if the data does not end with it, then counts separators; a single trailing separator is
//! therefore not a line of its own, and an unterminated last line is one. Spec card §7.5
//! ("a last line without a terminator gets one on output") follows from keeping the line's
//! bytes here and writing the delimiter when the row is emitted.

/// upstream: src/uu/shuf/src/shuf.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
/// (`split_seps`), verbatim: it is pure code with no I/O (08 §1.1 approach 1), and its two
/// rules are the reference's — a single trailing separator is ignored, an empty input is
/// no elements at all.
pub fn split_seps(data: &[u8], sep: u8) -> Vec<&[u8]> {
    // A single trailing separator is ignored.
    // If data is empty (and does not even contain a single 'sep'
    // to indicate the presence of an empty element), then behave
    // as if the input contained no elements at all.
    const PREDICTED_LINE_LENGTH: usize = 64;
    let predicted_capacity = data.len() / PREDICTED_LINE_LENGTH;
    let mut elements = Vec::with_capacity(predicted_capacity);
    elements.extend(data.split(|&b| b == sep));
    let _ = elements.pop_if(|e| e.is_empty());
    elements
}

#[cfg(test)]
mod tests {
    use super::*;

    // upstream: src/uu/shuf/src/shuf.rs (`mod test_split_seps`), the four unit tests of
    // the copied function, kept with their names.
    #[test]
    fn test_empty_input() {
        assert!(split_seps(b"", b'\n').is_empty());
    }

    #[test]
    fn test_single_blank_line() {
        let v = split_seps(b"\n", b'\n');
        assert_eq!(v.len(), 1);
        assert_eq!(v[0], b"");
    }

    #[test]
    fn test_with_trailing() {
        assert_eq!(split_seps(b"a\nb\nc\n", b'\n'), vec![b"a", b"b", b"c"]);
    }

    #[test]
    fn test_without_trailing() {
        assert_eq!(split_seps(b"a\nb\nc", b'\n'), vec![b"a", b"b", b"c"]);
    }

    /// The reference's `-z`: the delimiter is NUL, and a line may contain a newline.
    #[test]
    fn zero_delimiter_splits_at_nul() {
        let want: Vec<&[u8]> = vec![b"a\nb", b"c"];
        assert_eq!(split_seps(b"a\nb\0c\0", b'\0'), want);
    }
}
