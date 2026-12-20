// Code copied from vendor/uutils-* goes in this directory (08 §1.1): keep the MIT
// header and add `// upstream: <path>@<commit>` markers to every copied item.
//
// `mkdir`'s algorithm comes from GNU (src/mkdir.c, lib/mkdir-p.c, lib/mkancesdirs.c), not
// from upstream: uutils creates each *lexical* parent with `std::fs` and `path.exists()`
// and shapes the process umask with `rustix` (see UPSTREAM.md for the per-function record).
// What is copied from upstream is its option-argument table (`uu_app`), in `args.rs`, and
// its ancestor-collection shape, below.

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

/// The list of ancestor directories to create for `path`, outermost first.
///
/// upstream: src/uu/mkdir/src/mkdir.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
/// (`create_dir`, the "First pass: collect all parent directories" loop). Iterative rather
/// than recursive, as upstream says, so a deep path does not recurse.
///
/// gvnix: returns byte lengths inside `b` rather than `PathBuf`s, because GNU reports and
/// announces those prefixes by the operand's *own* text (lib/mkancesdirs.c:106 isolates a
/// component by writing `'\0'` at the separator): `mkdir -p a//b` says `created directory
/// 'a'`, `mkdir -p //a/b` says `//a`, and `.`/`..` components are skipped (lines 98 and
/// 110-112). Rust's `Path::parent` drops those and re-writes the separators.
pub fn ancestor_prefixes(b: &[u8], sep: impl Fn(u8) -> bool) -> Vec<usize> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let start = i;
        while i < b.len() && !sep(b[i]) {
            i += 1;
        }
        let end = i; // one past the component
        while i < b.len() && sep(b[i]) {
            i += 1;
        }
        if end == start {
            // leading or repeated separators: no component here (mkancesdirs.c:89-93 only
            // starts a component after a byte that is not a separator).
            continue;
        }
        if i >= b.len() {
            // nothing follows: this component is the operand's last one, made by the
            // caller as the target itself.
            break;
        }
        if !is_dot(&b[start..end]) {
            out.push(end);
        }
    }
    out
}

/// A `.` or `..` component: `mkancesdirs.c:98` ("Don't bother to make or test for `.`")
/// and lines 110-112 (`..` "must exist if its parent does").
fn is_dot(component: &[u8]) -> bool {
    component == b"." || component == b".."
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slash(b: u8) -> bool {
        b == b'/'
    }

    fn prefixes(s: &str) -> Vec<String> {
        let b = s.as_bytes();
        ancestor_prefixes(b, slash)
            .into_iter()
            .map(|n| String::from_utf8(b[..n].to_vec()).expect("utf-8 in"))
            .collect()
    }

    /// The prefixes GNU makes and announces, measured with
    /// `cargo xtask gnu-run mkdir -- -p -v <path>` and in coreutils' own tests/mkdir/p-v.sh.
    #[test]
    fn the_ancestor_list_is_gnus() {
        assert_eq!(prefixes("a/b/c"), ["a", "a/b"]);
        assert_eq!(prefixes("a/b"), ["a"]);
        assert_eq!(prefixes("a"), [] as [&str; 0]);
        assert_eq!(
            prefixes("a/"),
            [] as [&str; 0],
            "the last component, slash or not"
        );
        assert_eq!(prefixes("a/b/"), ["a"]);
        assert_eq!(prefixes("a//b"), ["a"], "cut at the first slash of a run");
        assert_eq!(prefixes("a//b//c"), ["a", "a//b"]);
        assert_eq!(prefixes("/a/b"), ["/a"], "the root is never made");
        assert_eq!(
            prefixes("//a/b"),
            ["//a"],
            "announced with the leading // (measured)"
        );
        assert_eq!(prefixes("///a/b"), ["///a"]);
        assert_eq!(prefixes("/a"), [] as [&str; 0]);
        assert_eq!(prefixes("/"), [] as [&str; 0]);
        assert_eq!(prefixes(""), [] as [&str; 0]);
    }

    /// `.` and `..` are not made as ancestors (mkancesdirs.c:98, 110-112); the target
    /// still is: `mkdir -p -v x/.` makes and reports `x` only, and `newdir/../sub`
    /// reports `newdir` then `newdir/../sub` (measured).
    #[test]
    fn dot_components_are_skipped() {
        assert_eq!(prefixes("d/././e"), ["d"]);
        assert_eq!(prefixes("x/."), ["x"]);
        assert_eq!(prefixes("x/./"), ["x"]);
        assert_eq!(prefixes("y/.."), ["y"]);
        assert_eq!(prefixes("a/../b"), ["a"]);
        assert_eq!(prefixes("./c1/c2"), ["./c1"]);
        assert_eq!(prefixes("./."), [] as [&str; 0]);
        assert_eq!(
            prefixes("a/.../../b"),
            ["a", "a/..."],
            "only `.` and `..` are skipped"
        );
    }
}
