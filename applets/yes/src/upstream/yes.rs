// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.
//
// Copied from uutils/coreutils (MIT), `src/uu/yes/src/yes.rs`: the two buffer builders, the
// only part of upstream that is not about writing to a raw stdout. The record is in
// ../../UPSTREAM.md.

use std::ffi::OsString;

// upstream: src/uu/yes/src/yes.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`args_into_buffer`),
// gvnix: the `itertools::intersperse` becomes the loop it stands for, because `itertools` is
// not one of this applet's dependencies (spec card §11). The buffer, the space between the
// words and the newline at the end are upstream's.
/// Create a buffer filled by words `i` separated by spaces, with a newline at the end.
///
/// The words are not merged into one another: that keeps [`repeat_content_to_capacity`]
/// simple, and the space and the newline stay where GNU's `fputs` loop puts them.
pub(crate) fn args_into_buffer<'a>(i: impl Iterator<Item = &'a OsString>) -> Vec<u8> {
    let mut buf = Vec::with_capacity(crate::BUF_SIZE);
    for (n, arg) in i.enumerate() {
        if n > 0 {
            buf.push(b' ');
        }
        buf.extend_from_slice(arg.as_encoded_bytes());
    }
    buf.push(b'\n');
    buf
}

// upstream: src/uu/yes/src/yes.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`repeat_content_to_capacity`), gvnix: the capacity is a parameter. Upstream reads
// `buf.capacity()`, which is the capacity `args_into_buffer` asked for and nothing more —
// in gvnix the number is the platform's answer (`crate::BUF_SIZE`, 04 §6), and taking it by
// value keeps the two ends of the `debug_assert` in one place. The doubling loop and the
// "a line already larger than the capacity is left alone" behaviour are upstream's.
/// Assumes buf holds a single output line forged from the command line arguments, copies it
/// repeatedly until the buffer holds as many copies as it can.
pub(crate) fn repeat_content_to_capacity(buf: &mut Vec<u8>, capacity: usize) {
    let line_len = buf.len();
    debug_assert!(line_len > 0, "buffer is not empty since we have newline");
    let target_size = line_len * (capacity / line_len); // 0 if line_len is already large enough

    while buf.len() < target_size {
        let to_copy = std::cmp::min(target_size - buf.len(), buf.len());
        debug_assert_eq!(to_copy % line_len, 0);
        buf.extend_from_within(..to_copy);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // upstream: tests/by-util/test_yes.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
    // (`test_prepare_buffer`). gvnix: the `#[cfg(not(any(target_os = "linux",
    // target_os = "android")))]` is gone — upstream skips the table on Linux because its
    // BUF_SIZE is Linux's pipe size there, while this function is given the capacity, so
    // the same table runs on every platform with the portable 16 KiB one.
    #[test]
    fn test_prepare_buffer() {
        let tests = [
            (150, 16350),
            (1000, 16000),
            (4093, 16372),
            (4099, 12297),
            (4111, 12333),
            (2, 16384),
            (3, 16383),
            (4, 16384),
            (5, 16380),
            (8192, 16384),
            (8191, 16382),
            (8193, 8193),
            (10000, 10000),
            (15000, 15000),
            (25000, 25000),
        ];

        for (line, final_len) in tests {
            let mut v = Vec::with_capacity(BUF);
            v.extend(std::iter::repeat_n(b'a', line));
            repeat_content_to_capacity(&mut v, BUF);
            assert_eq!(v.len(), final_len);
        }
    }

    /// The capacity upstream's non-Linux `BUF_SIZE` uses, which its test table is written
    /// against.
    const BUF: usize = 16 * 1024;

    // upstream: tests/by-util/test_yes.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`test_args_into_buf`)
    #[test]
    fn test_args_into_buf() {
        {
            let default_args = ["y".into()];
            let v = args_into_buffer(default_args.iter());
            assert_eq!(String::from_utf8(v).unwrap(), "y\n");
        }

        {
            let args = ["foo".into()];
            let v = args_into_buffer(args.iter());
            assert_eq!(String::from_utf8(v).unwrap(), "foo\n");
        }

        {
            let args = ["foo".into(), "bar    baz".into(), "qux".into()];
            let v = args_into_buffer(args.iter());
            assert_eq!(String::from_utf8(v).unwrap(), "foo bar    baz qux\n");
        }
    }

    // gvnix: added (G3): the pair of them is what the run loop writes, so the line the
    // buffer holds is pinned here for the words GNU's default and `-`-leading words.
    #[test]
    fn the_buffer_holds_one_repeated_line() {
        let words: Vec<OsString> = ["a", "b"].iter().map(OsString::from).collect();
        let mut buf = args_into_buffer(words.iter());
        repeat_content_to_capacity(&mut buf, 16);
        assert_eq!(buf, b"a b\na b\na b\na b\n"); // four whole lines, not one byte more
    }
}
