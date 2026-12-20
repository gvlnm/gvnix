// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.
//
// Copied from uutils/coreutils (MIT). See applets/dirname/UPSTREAM.md for the approach per
// item: the algorithm below is verbatim. Only upstream's Windows-only helpers are left out
// (spec card §6 defers Windows path handling; `unsafe`, `std::os::*` and platform `#[cfg]`
// are allowed only under src/platform/, 04 §6–§7), which leaves exactly the code upstream
// compiles to on Linux: `std::path::is_separator` is `b == b'/'` there, and
// `root_prefix_len` is 0.

// upstream: src/uu/dirname/src/dirname.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (upstream's `#[cfg(not(windows))]` version; the attribute is dropped because a platform
// `#[cfg]` may not appear outside src/platform/)
fn is_sep(b: u8) -> bool {
    std::path::is_separator(b as char)
}

// upstream: src/uu/dirname/src/dirname.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (upstream's `#[cfg(not(windows))]` version, attribute dropped as above)
fn root_prefix_len(_: &[u8]) -> usize {
    0
}

/// Perform dirname as pure string manipulation per POSIX/GNU behavior.
///
/// dirname should NOT normalize paths. It does simple string manipulation:
/// 1. Strip trailing slashes (unless path is all slashes)
/// 2. If ends with `/.` (possibly `//.` or `///.`), strip the `/+.` pattern
/// 3. Otherwise, remove everything after the last `/`
/// 4. If no `/` found, return `.`
/// 5. Strip trailing slashes from result (unless result would be empty)
///
/// Examples:
/// - `foo/.` → `foo`
/// - `foo/./bar` → `foo/.`
/// - `foo/bar` → `foo`
/// - `a/b/c` → `a/b`
/// - `C:\foo\bar` → `C:\foo` (Windows)
/// - `C:\foo` → `C:\` (Windows)
/// - `\\server\share\foo` → `\\server\share\` (Windows)
///
/// Per POSIX.1-2017 dirname specification and GNU coreutils manual:
/// - POSIX: <https://pubs.opengroup.org/onlinepubs/9699919799/utilities/dirname.html>
/// - GNU: <https://www.gnu.org/software/coreutils/manual/html_node/dirname-invocation.html>
///
/// See issue #8910 and similar fix in basename (#8373, commit c5268a897).
// upstream: src/uu/dirname/src/dirname.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (verbatim — every line, including the `root_len` guards that are no-ops when
// `root_prefix_len` returns 0, exactly as in upstream's Linux build)
pub fn dirname_string_manipulation(path_bytes: &[u8]) -> &[u8] {
    if path_bytes.is_empty() {
        return b".";
    }

    let mut bytes = path_bytes;
    let root_len = root_prefix_len(bytes);

    // Step 1: Strip trailing slashes (but not if the entire path is slashes)
    if bytes[root_len..].iter().copied().all(is_sep) {
        return &bytes[..root_len.max(1)];
    }

    while bytes.len() > root_len.max(1) && is_sep(bytes[bytes.len() - 1]) {
        bytes = &bytes[..bytes.len() - 1];
    }

    // Step 2: Check if it ends with `/.` and strip the `/+.` pattern
    if bytes.ends_with(b".") && bytes.len() >= 2 && is_sep(bytes[bytes.len() - 2]) {
        let dot_pos = bytes.len() - 1;
        // Find where the slashes before the dot start
        let mut slash_start = dot_pos - 1;
        while slash_start > 0 && is_sep(bytes[slash_start - 1]) {
            slash_start -= 1;
        }
        // Return the stripped result
        if slash_start == 0 {
            // Result would be empty
            return if is_sep(path_bytes[0]) {
                &path_bytes[..1]
            } else {
                b"."
            };
        }
        if slash_start < root_len {
            // NOTE: This gets optimized away on Unix, because root_len is 0.
            return &path_bytes[..root_len];
        }
        return &bytes[..slash_start];
    }

    // Step 3: Normal dirname - find last / and remove everything after it
    if let Some(last_slash_pos) = bytes.iter().copied().rposition(is_sep) {
        // Found a slash, remove everything after it
        let mut result = &bytes[..last_slash_pos];

        // Strip trailing slashes from result (but keep at least one if at the start)
        while result.len() > 1 && is_sep(result[result.len() - 1]) {
            result = &result[..result.len() - 1];
        }

        if result.is_empty() {
            return &bytes[..1];
        }

        if result.len() < root_len {
            // NOTE: This gets optimized away on Unix, because root_len is 0.
            return &bytes[..root_len];
        }
        return result;
    }

    // No slash found, return "."
    if root_len > 0 {
        // NOTE: This gets optimized away on Unix, because root_len is 0.
        return &bytes[..root_len];
    }
    b"."
}

#[cfg(test)]
mod tests {
    use super::dirname_string_manipulation as dirname;

    /// The pure algorithm, called directly (G3 item 4). Every expectation here is what the
    /// pinned GNU coreutils 9.4 prints for the same name; the golden text suite records the
    /// same cases from `cargo xtask gnu-run dirname -- …`, so the two agree by construction.
    fn d(s: &str) -> String {
        String::from_utf8(dirname(s.as_bytes()).to_vec())
            .expect("the algorithm only returns slices of its (valid UTF-8) input")
    }

    #[test]
    fn spec_card_pitfalls() {
        assert_eq!(d("a"), "."); // §7.1
        assert_eq!(d("//"), "/"); // §7.2
        assert_eq!(d("a//b//"), "a"); // §7.2
        assert_eq!(d("/a"), "/"); // §7.2
    }

    #[test]
    fn all_slash_names_stay_one_slash() {
        for s in ["/", "//", "///", "////////"] {
            assert_eq!(d(s), "/", "{s}");
        }
    }

    #[test]
    fn trailing_slashes_are_stripped_first() {
        assert_eq!(
            d("/root/alpha/beta/gamma/delta/epsilon/omega//"),
            "/root/alpha/beta/gamma/delta/epsilon"
        );
        assert_eq!(d("/usr/bin/sed/"), "/usr/bin");
        assert_eq!(d("a/b///"), "a");
        assert_eq!(d("///a//b//"), "///a");
        assert_eq!(d("/a/b/"), "/a");
    }

    #[test]
    fn a_trailing_dot_component_is_stripped_with_its_slashes() {
        assert_eq!(d("/home/dos/."), "/home/dos");
        assert_eq!(d("/home/dos//."), "/home/dos");
        assert_eq!(d("foo//."), "foo");
        assert_eq!(d("foo///."), "foo");
        assert_eq!(d("foo/./"), "foo");
        assert_eq!(d("/foo/bar/baz/."), "/foo/bar/baz");
        assert_eq!(d("/."), "/");
        assert_eq!(d("//."), "/");
        assert_eq!(d("/./"), "/");
        assert_eq!(d("/.//"), "/");
    }

    #[test]
    fn a_dot_component_in_the_middle_is_kept() {
        assert_eq!(d("foo/./bar"), "foo/.");
        assert_eq!(d("a/./b/./c"), "a/./b/.");
        assert_eq!(d("/path/./to/file"), "/path/./to");
        assert_eq!(d("/home/dos/.."), "/home/dos");
    }

    #[test]
    fn no_slash_means_current_directory() {
        for s in ["", ".", "a", "stdio.h", "-", "..", "x.y"] {
            assert_eq!(d(s), ".", "{s}");
        }
        // … and one slash anywhere makes the prefix the answer
        assert_eq!(d("a/.hidden"), "a");
        assert_eq!(d("a/"), ".");
        assert_eq!(d("./"), ".");
    }

    #[test]
    fn bytes_are_bytes_not_characters() {
        assert_eq!(d("/🌍/path/to/🦀.txt"), "/🌍/path/to");
        assert_eq!(
            String::from_utf8_lossy(dirname(b"test_\xFF\xFE/file.txt")),
            "test_\u{FFFD}\u{FFFD}"
        );
        assert_eq!(dirname(b"/a/x\xFF"), b"/a");
        assert_eq!(dirname(b"/x\xFF/"), b"/");
    }
}
