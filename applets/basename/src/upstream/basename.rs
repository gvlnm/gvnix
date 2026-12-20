// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.
//
// Copied from uutils/coreutils (MIT), `src/uu/basename/src/basename.rs`. The algorithm is
// verbatim; the only changes are the `uucore` helpers it called (04 §1 forbids a `uucore`
// dependency) and the return type, which no longer has an error case. See applets/basename/
// UPSTREAM.md for the record per item.

// spell-checker:ignore (ToDO) fullname

use std::ffi::OsStr;
use std::path::{PathBuf, is_separator};

// We return a Vec<u8>. Returning a seemingly more proper `OsString` would
// require back and forth conversions as we need a &[u8] for printing anyway.
//
// upstream: src/uu/basename/src/basename.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`basename`), verbatim apart from: `uucore::os_str_as_bytes(x)?` -> `x.as_encoded_bytes()`
// (no `uucore` dependency; on unix these are the same bytes, and there is no error case to
// propagate, so the `UResult` is gone), and `pub` so `run.rs` can call it.
/// The last component of `fullname`, with trailing path separators removed and `suffix`
/// stripped from it. Never touches the file system (spec card §7.4).
pub fn basename(fullname: &OsStr, suffix: &OsStr) -> Vec<u8> {
    let fullname_bytes = fullname.as_encoded_bytes(); // gvnix: was `uucore::os_str_as_bytes(fullname)?`

    // Path::components() normalizes a trailing `.` away. Inspect a trimmed view
    // first so `foo/./` yields `.`, while using the original path below keeps
    // platform-specific root paths intact.
    let mut path_end = fullname_bytes;
    while path_end
        .last()
        .is_some_and(|&byte| is_separator(char::from(byte)))
    {
        path_end = &path_end[..path_end.len() - 1];
    }
    if path_end.len() > 1
        && path_end.ends_with(b".")
        && is_separator(char::from(path_end[path_end.len() - 2]))
    {
        return b".".to_vec(); // gvnix: was `Ok(b".".into())`
    }

    // Convert to path buffer and get last path component
    let pb = PathBuf::from(fullname);

    pb.components().next_back().map_or(Vec::new(), |c| {
        let name = c.as_os_str();
        let name_bytes = name.as_encoded_bytes(); // gvnix: was `uucore::os_str_as_bytes(name)?`
        if name == suffix {
            name_bytes.to_vec() // gvnix: was `Ok(name_bytes.into())`
        } else {
            let suffix_bytes = suffix.as_encoded_bytes(); // gvnix: was `uucore::os_str_as_bytes(suffix)?`
            name_bytes
                .strip_suffix(suffix_bytes)
                .unwrap_or(name_bytes)
                .to_vec() // gvnix: was `.into()` inside `Ok(..)`
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(name: &str, suffix: &str) -> Vec<u8> {
        basename(OsStr::new(name), OsStr::new(suffix))
    }

    /// Every pitfall of spec card §7, plus the GNU behaviour the required text cases pin.
    /// Each expectation was checked with `cargo xtask gnu-run basename -- <args>`.
    #[test]
    fn strips_directories_and_suffixes_like_gnu() {
        assert_eq!(b("/usr/bin/sort", ""), b"sort");
        assert_eq!(b("include/stdio.h", ".h"), b"stdio");
        assert_eq!(b("/etc/passwd", ""), b"passwd");
        assert_eq!(b("a/b", ""), b"b");
        assert_eq!(b("/path/to/🦀.txt", ""), "🦀.txt".as_bytes());
        assert_eq!(b("/path/to/file🎯.emoji", ".emoji"), "file🎯".as_bytes());
    }

    #[test]
    fn trailing_separators_are_removed_first() {
        assert_eq!(b("/a/b/", ""), b"b");
        assert_eq!(b("a/b/", ""), b"b");
        assert_eq!(b("foo/bar///", ""), b"bar");
        assert_eq!(b("//foo//", ""), b"foo");
        assert_eq!(b("a//b", ""), b"b");
        assert_eq!(b("x/", "/"), b"x");
    }

    #[test]
    fn roots_and_dots() {
        assert_eq!(b("/", ""), b"/");
        assert_eq!(b("//", ""), b"/");
        assert_eq!(b("///", ""), b"/");
        assert_eq!(b("/", "/"), b"/");
        assert_eq!(b(".", ""), b".");
        assert_eq!(b("..", ""), b"..");
        assert_eq!(b("./", ""), b".");
        assert_eq!(b(".//", ""), b".");
        assert_eq!(b("/.", ""), b".");
        assert_eq!(b("foo/./", ""), b".");
        assert_eq!(b("foo/.//", ""), b".");
        assert_eq!(b("/foo/bar/.", ""), b".");
        assert_eq!(b("a/./b/", ""), b"b");
    }

    #[test]
    fn a_suffix_that_is_the_whole_name_is_kept() {
        assert_eq!(b(".h", ".h"), b".h");
        assert_eq!(b("/foo/bar/baz", "baz"), b"baz");
        assert_eq!(b("a/b", "b"), b"b");
        assert_eq!(b(".hidden", ".hidden"), b".hidden");
    }

    #[test]
    fn suffixes_that_do_not_match_change_nothing() {
        assert_eq!(b("a.b", ""), b"a.b");
        assert_eq!(b("a.b", ".c"), b"a.b");
        assert_eq!(b("a/abc", "c"), b"ab");
        assert_eq!(b("a/bc", "b"), b"bc");
        assert_eq!(b("/a", "/a"), b"a");
        assert_eq!(b("a-a", "-a"), b"a");
        assert_eq!(b("a--help", "--help"), b"a");
    }

    #[test]
    fn empty_names() {
        assert_eq!(b("", ""), Vec::<u8>::new());
        assert_eq!(b("", "."), Vec::<u8>::new());
        assert_eq!(b("/", ""), b"/");
        // operand bytes that are not valid UTF-8 are covered by the ported upstream test
        // `test_invalid_utf8_args` (building such an `OsString` needs `std::os`, which is
        // only allowed in src/platform/, 04 §6)
    }
}
