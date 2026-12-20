// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

//! The pieces of upstream's `rm` that are pure: which name a path ends with, how a path
//! is spelled after a run of trailing slashes, whether a name is `/`.
//!
//! Everything here is copied from the pinned upstream and changed only where the change is
//! marked `// gvnix:` (08 §1.1). The I/O of `remove`/`handle_dir`/`excise` is not here: it
//! is `src/run.rs`, which follows GNU's `src/remove.c` (see `UPSTREAM.md`).

use std::path::Path;

// upstream: src/uu/rm/src/rm.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`path_is_current_or_parent_directory`, `is_separator`, lines 960-988), verbatim except:
// * it takes the bytes of the path instead of a `&Path` — `OsStr::as_encoded_bytes` is
//   the portable way to get them, and `os_str_as_bytes` is a `uucore` helper (04 §1);
// * `is_separator` is `std::path::is_separator`, which is the platform's separator
//   without a `cfg` (04 §6 forbids `cfg!`-style platform tests outside `src/platform/`;
//   `applets/mkdir/src/run.rs:470` does the same).
//
// GNU's test is `dot_or_dotdot (last_component (ent->fts_accpath))` (src/remove.c:470);
// `last_component` (gnulib `lib/dirname.h`) strips trailing slashes and takes what is
// left after the last one, which is what this does.
/// Whether `b` (the bytes of a path) names the current or the parent directory:
/// `.`, `./`, `..`, `../`, `d/.`, `a/b/..` — but not `.hidden`, `...`, or `d/x`.
pub fn path_is_current_or_parent_directory(b: &[u8]) -> bool {
    // Strip all trailing separators
    let trimmed = match b.iter().rposition(|&x| !is_separator(x)) {
        Some(i) => &b[..=i],
        None => return false, // all separators or empty
    };

    // Extract the last component (after the last separator)
    let last = match trimmed.iter().rposition(|&x| is_separator(x)) {
        Some(i) => &trimmed[i + 1..],
        None => trimmed,
    };

    last == b"." || last == b".."
}

fn is_separator(b: u8) -> bool {
    b == b'/' || std::path::is_separator(char::from(b)) // gvnix: see the note above
}

// upstream: src/uu/rm/src/rm.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`clean_trailing_slashes`, lines 1077-1108), the algorithm as upstream has it except
// for the one fix marked below; the length to keep is computed the same way, from the last
// non-separator position, so that `d/../////` becomes `d/../` and `/////` becomes `/`.
// Adapted only in how the path is handed over and returned (bytes in, a length out; the
// caller keeps its own `Path`), which removes both `OsStr::from_bytes` and the
// `cfg(not(unix))` UTF-8 branch.
/// How long `b` stays once repeated trailing separators are collapsed to one: the trim
/// GNU's `fts_open` applies to every command-line argument (`lib/fts.c:469-478`: "If
/// there are two or more trailing slashes, trim all but one, but don't change `//` to
/// `/`, and do map `///` to `/`"). `rm -rv d//` therefore reports `removed directory 'd/'`
/// and `rm -rv e///` reports `removed directory 'e/'` (measured).
pub fn trimmed_path_len(b: &[u8]) -> usize {
    // gvnix: fix — the loop as upstream has it scans forward for the first non-separator
    // and keeps it, which leaves a path made *only* of separators unchanged (`///` stays
    // `///`, where GNU answers `/`). The two conditions are GNU's, applied from the end.
    let mut len = b.len();
    if 2 < len && b[len - 1] == b'/' {
        while 1 < len && b[len - 2] == b'/' {
            len -= 1;
        }
    }
    len
}

/// `clean_trailing_slashes`: `p` without its repeated trailing separators.
pub fn clean_trailing_slashes(p: &Path) -> &Path {
    let b = p.as_os_str().as_encoded_bytes();
    let n = trimmed_path_len(b);
    // gvnix: the slice is a whole prefix of the path, cut at a non-separator byte or at
    // the root, so it is a path again (see `applets/mkdir/src/platform/*.rs:path_prefix`).
    Path::new(crate::platform::os_from_bytes(&b[..n]))
}

// upstream: src/uu/rm/src/rm.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`is_root_path`, lines 760-780), with the I/O adapted: `path.has_root() && path.parent().is_none()` becomes the same test on the
// bytes (no syscall, the cheap case first), and `uucore::fs::path_is_root_dir` (an
// `lstat(".")`/`stat(".")` of its own) is replaced by comparing against the `(dev, ino)`
// of `/` that the caller took once — which is exactly GNU's `ROOT_DEV_INO_CHECK`
// (src/remove.c:483-488, `lib/root-dev-ino.h:30-31`). The `#[cfg(not(unix))]` canonicalize
// fallback is dropped: `FileMeta::identity` is `None` where the platform has no
// `(dev, ino)`, and then `/` is not recognisable either way.
/// Whether `p` *is* the root directory: the name `/` itself (or `/` with the trailing
/// slashes trimmed), or any name whose `(dev, ino)` is the root's `root`.
pub fn is_root_path(p: &Path, root: Option<(u64, u64)>, here: Option<(u64, u64)>) -> bool {
    let b = p.as_os_str().as_encoded_bytes();
    // The literal "/", with any number of slashes: no syscall needed.
    if !b.is_empty() && b.iter().all(|&c| is_separator(c)) {
        return true;
    }
    // Otherwise settle by (st_dev, st_ino): a bind mount of "/" is a directory whose path
    // never resolves to "/", so a name check misses it (symlinks too).
    match (root, here) {
        (Some(r), Some(h)) => r == h,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;
    use std::path::Path;

    /// Upstream's own table (`src/uu/rm/src/rm.rs`, `mod path_tests`), ported as a unit
    /// test of the same name in `tests/uutils.rs`; the byte form is what `run` uses.
    #[test]
    fn path_is_current_or_parent_directory_is_upstreams() {
        for p in [
            ".", "./", ".//", "..", "../", "..//", "d/.", "d/./", "d/..", "d/../", "a/b/.",
            "a/b/..",
        ] {
            assert!(path_is_current_or_parent_directory(p.as_bytes()), "{p}");
        }
        for p in [
            "file", ".hidden", "..hidden", "dir/file", "...", "", "/", "///", "d./", "d.//",
        ] {
            assert!(!path_is_current_or_parent_directory(p.as_bytes()), "{p}");
        }
    }

    /// The `lib/fts.c:469-478` rule, measured with `cargo xtask gnu-run rm -- -rv d//`.
    #[test]
    fn trailing_slashes_collapse_to_one() {
        for (input, want) in [
            ("d", "d"),
            ("d/", "d/"),
            ("d//", "d/"),
            ("d///", "d/"),
            ("d/..///", "d/../"),
            ("/", "/"),
            ("//", "//"), // "don't change // to /"
            ("///", "/"),
            ("////", "/"),
            ("", ""),
            ("f", "f"),
            ("f/x/", "f/x/"),
        ] {
            let got = clean_trailing_slashes(Path::new(input))
                .as_os_str()
                .to_os_string();
            assert_eq!(got, OsString::from(want), "{input}");
        }
    }

    /// `/` by name, and by `(dev, ino)` for anything else that is the root.
    #[test]
    fn root_paths() {
        for p in ["/", "//", "///"] {
            assert!(is_root_path(Path::new(p), None, None), "{p}");
        }
        assert!(!is_root_path(Path::new("/tmp"), None, None));
        assert!(!is_root_path(Path::new("/tmp"), Some((1, 2)), None));
        assert!(is_root_path(Path::new("/tmp"), Some((1, 2)), Some((1, 2))));
        assert!(!is_root_path(Path::new("/tmp"), Some((1, 2)), Some((1, 3))));
    }
}
