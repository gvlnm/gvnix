// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.
//
// Copied from uutils/coreutils (MIT); see applets/realpath/UPSTREAM.md for the approach
// per item. `make_path_relative_to` is verbatim (08 §1.1 approach 1 — it is pure).
// `path_prefix` is GNU's own (coreutils-9.4 `src/realpath.c:110-137`), ported because
// upstream reaches the same decision through `Path::starts_with` and the spec card (§7.3)
// makes GNU the reference.

// upstream: src/uucore/src/lib/features/fs.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`make_path_relative_to`, lines 765-785), verbatim except for the import line.
//
// It is uutils' port of GNU `src/relpath.c` (`relpath`, lines 87-133, with
// `path_common_prefix` at 29-58), and the two agree wherever both can be reached: the
// canonical paths here are absolute and never start with `//` on Linux
// (`DOUBLE_SLASH_IS_DISTINCT_ROOT` is false, lib/canonicalize.c:37-39), so GNU's
// `common_index` is never 0 and its character-wise scan cuts at the last common component
// boundary, which is what `components()` does. Measured:
// `cargo xtask gnu-run realpath -- -m --relative-to=prefix prefixed/1` prints
// `../prefixed/1` and `--relative-to=/usr/bin /usr/share/doc` prints `../share/doc`,
// which is what this function gives.
use std::path::{Component, Path, PathBuf};

/// Converts absolute `path` to be relative to absolute `to` path.
pub fn make_path_relative_to<P1: AsRef<Path>, P2: AsRef<Path>>(path: P1, to: P2) -> PathBuf {
    let path = path.as_ref();
    let to = to.as_ref();
    let common_prefix_size = path
        .components()
        .zip(to.components())
        .take_while(|(first, second)| first == second)
        .count();
    let path_suffix = path
        .components()
        .skip(common_prefix_size)
        .map(Component::as_os_str);
    let mut components: Vec<_> = to
        .components()
        .skip(common_prefix_size)
        .map(|_| Component::ParentDir.as_os_str())
        .chain(path_suffix)
        .collect();
    if components.is_empty() {
        components.push(Component::CurDir.as_os_str());
    }
    components.iter().collect()
}

/// `path_prefix` (realpath.c:110-137): is `prefix` a parent of, or equal to, `path` — both
/// already canonical, so the only question is whether the strings split at a component
/// boundary. The special cases for `/` and `//` are GNU's; `//` cannot appear in a
/// canonical name on Linux, but keeping them costs nothing and matches the source.
pub fn path_prefix(prefix: &[u8], path: &[u8]) -> bool {
    // `We already know prefix[0] and path[0] are '/'` (realpath.c:115)
    let (prefix, path) = (&prefix[1..], &path[1..]);

    // `'/' is the prefix of everything except '//'` (realpath.c:119-122)
    if prefix.is_empty() {
        return path.first() != Some(&b'/');
    }

    // `'//' is a prefix of any double-slash path` (realpath.c:124-126)
    if prefix[0] == b'/' && prefix.len() == 1 {
        return path.first() == Some(&b'/');
    }

    // `Any other prefix has a non-slash portion.` (realpath.c:128-136)
    let mut i = 0;
    while i < prefix.len() && i < path.len() && prefix[i] == path[i] {
        i += 1;
    }
    i == prefix.len() && (i == path.len() || path.get(i) == Some(&b'/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `path_prefix`, from the C's own comments (realpath.c:110-137).
    #[test]
    fn a_canonical_prefix_ends_at_a_component_boundary() {
        for (prefix, path, want) in [
            ("/", "/a", true),
            ("/", "/", true),
            ("//", "//a", true),
            ("//", "/a", false),
            ("/a", "/a", true),
            ("/a", "/a/b", true),
            ("/a", "/ab", false),
            ("/a/b", "/a", false),
            ("/a/b", "/a/bc", false),
            ("/a/b", "/a/b/", true),
            ("/usr", "/usr/local", true),
            ("/usr/local", "/usr", false),
            ("/usr/local", "/usr/share", false),
        ] {
            assert_eq!(
                path_prefix(prefix.as_bytes(), path.as_bytes()),
                want,
                "{prefix:?} {path:?}"
            );
        }
    }

    /// `make_path_relative_to`, on the pairs GNU's own examples use (each line was checked
    /// with `cargo xtask gnu-run realpath -- <args>`; see the notes on the function).
    #[test]
    fn relative_paths_match_gnu_examples() {
        let r = |path: &str, to: &str| {
            make_path_relative_to(Path::new(path), Path::new(to))
                .as_os_str()
                .as_encoded_bytes()
                .to_vec()
        };
        assert_eq!(r("/usr/share/doc", "/usr/bin"), b"../share/doc");
        assert_eq!(r("/work/prefixed/1", "/work/prefix"), b"../prefixed/1");
        assert_eq!(r("/work/prefix/1", "/work/prefixed"), b"../prefix/1");
        assert_eq!(r("/work/prefixed/1", "/work/prefixed"), b"1");
        assert_eq!(r("/work", "/work"), b".");
        assert_eq!(r("/work", "/work/d"), b"..");
        assert_eq!(r("/", "/usr"), b"..");
        assert_eq!(r("/usr", "/"), b"usr");
    }
}
