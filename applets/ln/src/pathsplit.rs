//! The path-text helpers `ln` needs, as gnulib computes them — `ln.c` builds every
//! destination name and every diagnostic from these, and its behaviour on trailing slashes,
//! repeated slashes and an empty operand comes from them, so they are ported from the C
//! rather than written against `std::path` (which answers differently: `Path::new("d/").
//! file_name()` is `Some("d")`, gnulib's `last_component("d/")` is `""`).
//!
//! All of them work on bytes, as the C does: a file name is a byte string, and a name that
//! is not valid UTF-8 has to reach `linkat(2)` and the messages unchanged.
//!
//! Why fresh (08 §1.1 approach 4, recorded in UPSTREAM.md): the vendored uutils tree has
//! no equivalent of `file_name_concat`, `last_component`, `base_len`,
//! `strip_trailing_slashes` or `dir_name` for `ln` — `uucore::fs` has `dir_strip_dot_for_
//! creation` (mkdir's) and `path_ends_with_terminator`, neither of which is these. The
//! `dir_name` is the exception: it is upstream's, copied verbatim in
//! src/upstream/dirname.rs, and `dir_name` below is that function.

/// `ISSLASH (c)` (lib/filename.h): `/`, and `\` on Windows.
fn is_slash(b: u8) -> bool {
    std::path::is_separator(b.into())
}

/// `last_component` (coreutils-9.4 lib/basename-lgpl.c:29-50) as a subslice: the last
/// non-slash run, or the empty slice for a name that is all slashes.
pub fn last_component(name: &[u8]) -> &[u8] {
    // `FILE_SYSTEM_PREFIX_LEN` is 0 on a POSIX system without drive letters.
    let mut base = 0usize;
    while base < name.len() && is_slash(name[base]) {
        base += 1;
    }
    let mut p = base;
    let mut last_was_slash = false;
    while p < name.len() {
        if is_slash(name[p]) {
            last_was_slash = true;
        } else if last_was_slash {
            base = p;
            last_was_slash = false;
        }
        p += 1;
    }
    &name[base..]
}

/// `base_len` (lib/basename-lgpl.c:53-70): the length of `name` with the trailing
/// separator run collapsed to nothing — `"///"` keeps one, and `DOUBLE_SLASH_IS_DISTINCT_
/// ROOT` is 0 on Linux (lib/canonicalize.c:37-39), so `"//"` is the root like `"/"`.
pub fn base_len(name: &[u8]) -> usize {
    let mut len = name.len();
    while len > 1 && is_slash(name[len - 1]) {
        len -= 1;
    }
    len
}

/// `strip_trailing_slashes` (lib/stripslash.c:31-44) as a subslice: the name with its last
/// component's trailing slashes cut. `ln.c:672` applies it to the `dest_base` pointer of the
/// concatenation, which is the same as cutting the whole string there.
pub fn strip_trailing_slashes(name: &[u8]) -> &[u8] {
    let base = last_component(name);
    let start = name.len() - base.len();
    if base.is_empty() {
        // `"///"` → `"/"`: `last_component` returns "" for a file system root.
        let l = base_len(name);
        return &name[..l];
    }
    let end = start + base_len(base);
    &name[..end]
}

/// `mfile_name_concat` (lib/filenamecat-lgpl.c:48-90): `dir` and `base` with the one
/// separator they need. Returns the name and the index at which `base` begins (the C's
/// `*base_in_result`), which `ln.c:670-672` uses as `dest_base`.
pub fn file_name_concat(dir: &[u8], base: &[u8]) -> (Vec<u8>, usize) {
    let dirbase = last_component(dir);
    let dirbaselen = base_len(dirbase);
    let dirlen = (dir.len() - dirbase.len()) + dirbaselen;
    let sep: Option<u8> = if dirbaselen > 0 {
        // `DIR is not a file system root, so separate with / if needed.`
        if !is_slash(dir[dirlen - 1]) && !base.first().is_some_and(|b| is_slash(*b)) {
            gvnix_applet_api::joint(&dir[..dirlen]).bytes().next()
        } else {
            None
        }
    } else if base.first().is_some_and(|b| is_slash(*b)) {
        // `DIR is a file system root and BASE begins with a slash` → `.`
        Some(b'.')
    } else {
        None
    };
    let mut out = Vec::with_capacity(dirlen + sep.is_some() as usize + base.len());
    out.extend_from_slice(&dir[..dirlen]);
    if let Some(s) = sep {
        out.push(s);
    }
    let base_at = out.len();
    out.extend_from_slice(base);
    (out, base_at)
}

/// `dir_name` (lib/dirname.c:32-38): the directory part of a name, `"."` for a name with
/// no directory. `ln.c:126-131` takes `dir_name (target)` before canonicalizing it, "as the
/// last component could be an existing symlink".
///
/// This is upstream's byte function, not a C port: `mdir_name` (lib/dirname-lgpl.c:32-53,
/// 71-86) and it answer the same for every input `ln` can build — the table in the tests
/// below is gnulib's behaviour, checked case by case.
pub fn dir_name(file: &[u8]) -> &[u8] {
    crate::upstream::dirname::dirname_string_manipulation(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(x: &str) -> Vec<u8> {
        x.as_bytes().to_vec()
    }

    /// `last_component`/`base_len`, from the gnulib test cases (the ones the C's own
    /// `gnulib-tests/test-dirname.c` lists for these functions).
    #[test]
    fn last_component_cuts_at_the_last_separator_run() {
        for (name, want) in [
            ("a/b/c", "c"),
            // the C keeps the trailing separators in what it returns and lets `base_len`
            // cut them (`base_len ("b/")` is 1), which is what `strip_trailing_slashes` does
            ("a/b/", "b/"),
            ("a/b//", "b//"),
            ("/", ""),
            ("//", ""),
            ("", ""),
            ("c", "c"),
            ("./d", "d"),
            ("..", ".."),
            ("a/.b", ".b"),
        ] {
            assert_eq!(
                last_component(name.as_bytes()),
                s(want).as_slice(),
                "{name}"
            );
        }
    }

    #[test]
    fn base_len_collapses_a_trailing_separator_run_to_one() {
        for (name, want) in [
            ("c", 1),
            ("c/", 1),
            ("c//", 1),
            ("/", 1),
            ("//", 1),
            ("", 0),
        ] {
            assert_eq!(base_len(name.as_bytes()), want, "{name}");
        }
    }

    #[test]
    fn strip_trailing_slashes_keeps_a_root() {
        for (name, want) in [("a/b/", "a/b"), ("a/b//", "a/b"), ("///", "/"), ("", "")] {
            assert_eq!(
                std::str::from_utf8(strip_trailing_slashes(name.as_bytes())).unwrap_or(""),
                want,
                "{name}"
            );
        }
    }

    /// `file_name_concat`, the cases `ln.c:669-672` reaches: the target directory as the
    /// user wrote it, and the operand's last component.
    #[test]
    fn concat_adds_exactly_one_separator() {
        for (dir, base, want, base_at) in [
            ("d", "a", "d/a", 2),
            ("d/", "a", "d/a", 2),
            ("d//", "a", "d/a", 2),
            (".", "a", "./a", 2),
            ("/", "/a", "/./a", 2),
            ("/", "a", "/a", 1),
            ("", "a", "a", 0),
            ("", "", "", 0),
            ("/a/", "b", "/a/b", 3),
        ] {
            let (got, at) = file_name_concat(s(dir).as_slice(), s(base).as_slice());
            assert_eq!(got, s(want).as_slice(), "{dir:?} {base:?}");
            assert_eq!(at, base_at, "{dir:?} {base:?}");
        }
    }

    /// `dir_name`, which `-r` needs (ln.c:126-131).
    #[test]
    fn dir_name_matches_gnulib() {
        for (name, want) in [
            ("a/b", "a"),
            ("a", "."),
            ("", "."),
            ("/a", "/"),
            ("/", "/"),
            ("//", "/"),
            ("./a", "."),
            ("a/.", "a"),
            ("..", "."),
            ("a/./b", "a/."),
            // a name whose only component ends in separators has no directory: `dir_len`
            // starts at `last_component (file) - file`, which is 0 for "a/" because
            // `last_component` returns the whole name. `basename a/` is "a", `dirname a/`
            // is "." — the same pair GNU gives (measured, tests/golden/text.yaml).
            ("a/", "."),
            ("a//", "."),
            ("./", "."),
        ] {
            assert_eq!(
                std::str::from_utf8(dir_name(name.as_bytes())).unwrap_or(""),
                want,
                "{name}"
            );
        }
    }
}
