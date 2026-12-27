//! The path-text helpers GNU's `cp` uses, ported from gnulib. `cp` builds every
//! destination name by concatenation and never canonicalises one (04 §4 has no "normalize
//! this path" and GNU has none either), so these decide what the names in the output, the
//! messages and the file system actually are.
//!
//! Not one of them is a `std::path` call in disguise: `Path::parent` keeps a trailing
//! slash's empty component, `Path::join` pushes `..` as a component, and `Path::file_name`
//! answers `None` for `a/..` where gnulib answers `..`. Every difference below is marked
//! with the C it follows (lib/dirname-lgpl.c, lib/filenamecat-lgpl.c, lib/xdpath-obj.c of
//! coreutils 9.4).

/// A `/` (or, on Windows, a `\`): gnulib's `ISSLASH`, via `std::path::is_separator`
/// (04 §6 keeps the platform's idea of a separator in `src/platform/`).
fn is_slash(b: u8) -> bool {
    b == b'/' || std::path::is_separator(char::from(b))
}

/// `last_component (file)`: the index at which the final name component begins — after the
/// last slash that is not trailing, so `a/b/` → 2 and `a/..` → 2.
pub fn last_component(p: &[u8]) -> usize {
    let mut i = p.len();
    // Skip trailing slashes.
    while i > 0 && is_slash(p[i - 1]) {
        i -= 1;
    }
    // Find the slash before the last component.
    while i > 0 && !is_slash(p[i - 1]) {
        i -= 1;
    }
    i
}

/// `base_len (base)`: the length of the name component starting at `base`, trailing slashes
/// included only when the component is all slashes (`/`).
fn base_len(p: &[u8], at: usize) -> usize {
    let mut len = 0;
    while at + len < p.len() && !is_slash(p[at + len]) {
        len += 1;
    }
    if len == 0 {
        // an empty or all-slash last component: gnulib counts the slashes
        while at + len < p.len() && is_slash(p[at + len]) {
            len += 1;
        }
    }
    len
}

/// The last component of `p` as bytes.
pub fn basename(p: &[u8]) -> &[u8] {
    let at = last_component(p);
    let len = base_len(p, at);
    &p[at..at + len]
}

/// `dir_len (file)`: the length of the leading directory part, with redundant slashes
/// before the final component stripped, and `0` for a name with no directory part. A
/// leading `/` keeps length 1, so `dir_name ("/x")` is `/`.
pub fn dir_len(p: &[u8]) -> usize {
    let mut prefix = 0usize;
    if !p.is_empty() && is_slash(p[0]) {
        // `DOUBLE_SLASH_IS_DISTINCT_ROOT`: `//x` is a root of its own on POSIX.
        prefix = if p.len() > 1 && is_slash(p[1]) && p.len() > 2 && !is_slash(p[2]) {
            2
        } else {
            1
        };
    }
    let mut length = last_component(p);
    while prefix < length {
        if !is_slash(p[length - 1]) {
            break;
        }
        length -= 1;
    }
    length
}

/// `mdir_name (file)`: `dir_name`'s result, which is `.` for a bare name (never the empty
/// string) and `/` for a name in the root.
pub fn dir_name(p: &[u8]) -> Vec<u8> {
    let length = dir_len(p);
    if length == 0 {
        b".".to_vec()
    } else {
        p[..length].to_vec()
    }
}

/// `mfile_name_concat (dir, base)` (lib/filenamecat-lgpl.c:36-79): `dir` cut at the end of
/// its last component (`last_component` + `base_len`, so trailing slashes go away), then a
/// separator when neither side supplies one, then `base` as it stands — `d` + `/x` really
/// does give `d//x`. An empty `dir` with an absolute `base` gets a `.` between them.
///
/// Returns the result and the index in it where `base` begins — `do_copy`'s
/// `arg_in_concat`, which is what `--parents` and `dst_relname` are measured from.
pub fn file_name_concat(dir: &[u8], base: &[u8]) -> (Vec<u8>, usize) {
    let dirbase = last_component(dir);
    let dirbaselen = base_len(dir, dirbase);
    let dirlen = dirbase + dirbaselen;
    let base_slash = base.first().copied().is_some_and(is_slash);
    let mut sep: Option<u8> = None;
    if dirbaselen > 0 {
        if !is_slash(dir[dirlen - 1]) && !base_slash {
            sep = gvnix_applet_api::joint(&dir[..dirlen]).bytes().next();
        }
    } else if base_slash {
        sep = Some(b'.');
    }
    let mut out = dir[..dirlen].to_vec();
    if let Some(c) = sep {
        out.push(c);
    }
    let at = out.len();
    out.extend_from_slice(base);
    (out, at)
}

/// `strip_trailing_slashes (file)`: whether anything was removed. `--strip-trailing-slashes`
/// is out of scope (spec card §3), but `do_copy` calls this on the *destination* component
/// of every `--parents` and plain target-directory name (cp.c:712, 738-741).
pub fn strip_trailing_slashes(p: &mut Vec<u8>) -> bool {
    let mut n = p.len();
    if n > 1 {
        while n > 1 && is_slash(p[n - 1]) {
            n -= 1;
        }
    }
    let changed = n != p.len();
    p.truncate(n);
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(x: &str) -> Vec<u8> {
        x.as_bytes().to_vec()
    }

    /// gnulib's `last_component`/`base_len`/`dir_len`/`dir_name`, measured against the C:
    /// `dir_name ("a")` is `.`, `dir_name ("a/")` is `a`, `dir_name ("/a")` is `/`,
    /// `dir_name ("a//b")` is `a`, and `..` is a name like any other.
    #[test]
    fn the_cuts_are_gnulibs() {
        for (input, want) in [
            ("a", "."),
            ("a/b", "a"),
            ("a//b", "a"),
            // `dir_len ("a/")` is 0: the trailing slash is not part of the last
            // component, and there is no other one. `dirname(1)` answers `a`; the library
            // function `cp` uses answers `.` (lib/dirname-lgpl.c:32-55, 73-88).
            ("a/", "."),
            ("a//", "."),
            ("/a", "/"),
            ("/", "."),
            ("a/..", "a"),
            ("..", "."),
            (".", "."),
            ("a/b/", "a"),
            ("", "."),
        ] {
            assert_eq!(dir_name(&s(input)), s(want), "dir_name({input:?})");
        }
        for (input, want) in [
            ("a", "a"),
            ("a/b", "b"),
            ("a/", "a"),
            ("/a", "a"),
            ("/", "/"),
            ("a/..", ".."),
            ("", ""),
        ] {
            assert_eq!(basename(&s(input)), s(want), "last_component({input:?})");
        }
    }

    /// `mfile_name_concat`: the separator is added only when neither side has one — `d` +
    /// `/x` is `d/x`, `/` + `/x` is `//x` — and an empty `dir` with an absolute `base` gets
    /// a `.` between them. The returned index is where the base begins (`arg_in_concat`).
    #[test]
    fn concatenation_adds_exactly_one_separator() {
        for (dir, base, want) in [
            ("d", "x", "d/x"),
            ("d/", "x", "d/x"),
            ("d//", "x", "d/x"),
            ("d", "/x", "d/x"),
            ("/", "/x", "//x"),
            ("", "/x", "./x"),
            ("", "x", "x"),
            (".", "x", "./x"),
            ("d", "", "d/"),
        ] {
            let (got, at) = file_name_concat(&s(dir), &s(base));
            assert_eq!(got, s(want), "{dir:?} + {base:?}");
            assert_eq!(&got[at..], s(base), "the base index of {dir:?} + {base:?}");
        }
    }

    /// An absolute `base` keeps its own leading slash in the result, and `at` points at it:
    /// that is what `--parents /tmp/x/y t` uses as the source name (`src = dir +
    /// src_offset`, cp.c:421) and what its verbose line prints.
    #[test]
    fn an_absolute_base_keeps_its_leading_slash() {
        for (dir, base, want, at) in [
            ("t", "/tmp/x", "t/tmp/x", 1),
            ("t/", "/tmp/x", "t/tmp/x", 1),
            ("/", "/tmp/x", "//tmp/x", 1),
            ("t", "x", "t/x", 2),
        ] {
            let (got, got_at) = file_name_concat(&s(dir), &s(base));
            assert_eq!(got, s(want), "{dir:?} + {base:?}");
            assert_eq!(got_at, at, "{dir:?} + {base:?}");
        }
    }

    /// Trailing slashes: removed, except on a root.
    #[test]
    fn stripping_keeps_a_root() {
        for (input, want) in [("a/", "a"), ("a//", "a"), ("/", "/"), ("a", "a"), ("", "")] {
            let mut v = s(input);
            strip_trailing_slashes(&mut v);
            assert_eq!(v, s(want), "{input:?}");
        }
    }
}
