// upstream: tests/by-util/test_basename.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2), copied with only the `uutests`
//! imports changed to `gvnix_test` — plus the five marked adaptations listed in UPSTREAM.md
//! ("Excluded upstream tests" is empty: all 31 port). Every deviation from the upstream
//! text is marked `// gvnix:` and was proven against the pinned GNU coreutils 9.4 with
//! `cargo xtask gnu-run basename -- …`. Run with `cargo xtask uutils-tests basename`.

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

// spell-checker:ignore (words) reallylongexecutable nbaz

use gvnix_test::new_ucmd;

#[test]
fn test_help() {
    // gvnix: only the long forms plus their unambiguous abbreviations (glibc allows those).
    // GNU coreutils 9.4 has no short help option for basename — `basename -h x` is an
    // invalid option — while upstream's `uu_app()` lets clap add `-h`; see the
    // `Upstream bugs found` section of UPSTREAM.md.
    for help_flg in ["--help", "--he", "--h"] {
        new_ucmd!()
            .arg(help_flg)
            .succeeds()
            .no_stderr()
            .stdout_contains("Usage:");
    }
    new_ucmd!()
        .args(&["-h", "/x/y"])
        .fails()
        .no_stdout()
        .stderr_contains("invalid option -- 'h'");
}

#[test]
fn test_version() {
    // gvnix: only the long form and its abbreviations, for the same reason as `test_help`:
    // GNU 9.4 rejects `-V` (invalid option), which clap's automatic flags accept.
    for version_flg in ["--version", "--ver", "--v"] {
        assert!(
            new_ucmd!()
                .arg(version_flg)
                .succeeds()
                .no_stderr()
                .stdout_str()
                .starts_with("basename")
        );
    }
    new_ucmd!()
        .arg("-V")
        .fails()
        .no_stdout()
        .stderr_contains("invalid option -- 'V'");
}

#[test]
fn test_directory() {
    new_ucmd!()
        .args(&["/root/alpha/beta/gamma/delta/epsilon/omega/"])
        .succeeds()
        .stdout_only("omega\n");
}

#[test]
fn test_file() {
    new_ucmd!()
        .args(&["/etc/passwd"])
        .succeeds()
        .stdout_only("passwd\n");
}

#[test]
fn test_trailing_separators() {
    for (path, expected) in [
        ("foo/bar", "bar\n"),
        ("foo/bar/", "bar\n"),
        ("foo/bar///", "bar\n"),
        ("foo/./", ".\n"),
        ("foo/.//", ".\n"),
    ] {
        new_ucmd!().arg(path).succeeds().stdout_only(expected);
    }

    let separator = std::path::MAIN_SEPARATOR;
    let native_dot_path = format!("foo{separator}.{separator}{separator}");
    new_ucmd!()
        .arg(native_dot_path)
        .succeeds()
        .stdout_only(".\n");

    let root = if cfg!(windows) { "\\\n" } else { "/\n" };
    for path in ["/", "//", "///"] {
        new_ucmd!().arg(path).succeeds().stdout_only(root);
    }
}

#[test]
fn test_remove_suffix() {
    new_ucmd!()
        .args(&["/usr/local/bin/reallylongexecutable.exe", ".exe"])
        .succeeds()
        .stdout_only("reallylongexecutable\n");
}

#[test]
fn test_do_not_remove_suffix() {
    new_ucmd!()
        .args(&["/foo/bar/baz", "baz"])
        .succeeds()
        .stdout_only("baz\n");
}

#[test]
fn test_multiple_param() {
    for multiple_param in ["-a", "--multiple", "--mul"] {
        let path = "/foo/bar/baz";
        new_ucmd!()
            .args(&[multiple_param, path, path])
            .succeeds()
            .stdout_only("baz\nbaz\n");
    }
}

#[test]
fn test_suffix_param() {
    for suffix_param in ["-s", "--suffix", "--suf"] {
        let path = "/foo/bar/baz.exe";
        new_ucmd!()
            .args(&[suffix_param, ".exe", path, path])
            .succeeds()
            .stdout_only("baz\nbaz\n");
    }
}

#[test]
fn test_zero_param() {
    for zero_param in ["-z", "--zero", "--ze"] {
        let path = "/foo/bar/baz";
        new_ucmd!()
            .args(&[zero_param, "-a", path, path])
            .succeeds()
            .stdout_only("baz\0baz\0");
    }
}

fn expect_error(input: &[&str]) {
    assert!(
        !new_ucmd!()
            .args(input)
            .fails()
            .no_stdout()
            .stderr_str()
            .is_empty()
    );
}

#[test]
fn test_invalid_option() {
    let path = "/foo/bar/baz";
    expect_error(&["-q", path]);
}

#[test]
fn test_no_args() {
    expect_error(&[]);
}

#[test]
fn test_no_args_output() {
    new_ucmd!().fails().usage_error("missing operand");
}

#[test]
fn test_too_many_args() {
    expect_error(&["a", "b", "c"]);
}

#[test]
fn test_too_many_args_output() {
    new_ucmd!()
        .args(&["a", "b", "c"])
        .fails()
        // gvnix: only the quoted operand differs — GNU 9.4 prints it with the locale's
        // quotation marks (‘c’) in the reference container (LC_ALL=C.UTF-8), which is what
        // `quote_name(.., QuoteStyle::Locale)` gives; upstream's text uses ASCII quotes.
        .usage_error("extra operand \u{2018}c\u{2019}");
}

#[cfg(unix)]
#[test]
fn test_invalid_utf8_args() {
    // gvnix: `uucore::os_str_from_bytes` -> `OsStringExt::from_vec` (no uucore dependency).
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    let param = OsString::from_vec(b"/tmp/some-\xc0-file.k\xf3".to_vec());
    new_ucmd!()
        .arg(&param)
        .succeeds()
        .stdout_is_bytes(b"some-\xc0-file.k\xf3\n");

    let suffix = OsString::from_vec(b".k\xf3".to_vec());
    new_ucmd!()
        .arg(&param)
        .arg(&suffix)
        .succeeds()
        .stdout_is_bytes(b"some-\xc0-file\n");
}

#[test]
fn test_root() {
    let expected = if cfg!(windows) { "\\\n" } else { "/\n" };
    new_ucmd!().arg("/").succeeds().stdout_is(expected);
}

#[test]
fn test_double_slash() {
    // TODO The GNU tests seem to suggest that some systems treat "//"
    // as the same directory as "/" directory but not all systems. We
    // should extend this test to account for that possibility.
    let expected = if cfg!(windows) { "\\\n" } else { "/\n" };
    new_ucmd!().arg("//").succeeds().stdout_is(expected);
    new_ucmd!()
        .args(&["//", "/"])
        .succeeds()
        .stdout_is(expected);
    new_ucmd!()
        .args(&["//", "//"])
        .succeeds()
        .stdout_is(expected);
}

#[test]
fn test_triple_slash() {
    let expected = if cfg!(windows) { "\\\n" } else { "/\n" };
    new_ucmd!().arg("///").succeeds().stdout_is(expected);
}

#[test]
fn test_trailing_dot() {
    new_ucmd!().arg("/.").succeeds().stdout_is(".\n");
    new_ucmd!().arg("hello/.").succeeds().stdout_is(".\n");
    new_ucmd!().arg("/foo/bar/.").succeeds().stdout_is(".\n");
}

#[test]
fn test_simple_format() {
    new_ucmd!().args(&["a-a", "-a"]).succeeds().stdout_is("a\n");
    new_ucmd!()
        .args(&["a--help", "--help"])
        .succeeds()
        .stdout_is("a\n");
    new_ucmd!().args(&["a-h", "-h"]).succeeds().stdout_is("a\n");
    new_ucmd!().args(&["f.s", ".s"]).succeeds().stdout_is("f\n");
    new_ucmd!().args(&["a-s", "-s"]).succeeds().stdout_is("a\n");
    new_ucmd!().args(&["a-z", "-z"]).succeeds().stdout_is("a\n");
    new_ucmd!()
        .args(&["a", "b", "c"])
        .fails_with_code(1)
        // gvnix: GNU's locale quoting, as in `test_too_many_args_output`.
        .stderr_contains("extra operand \u{2018}c\u{2019}");
}

#[test]
fn test_invalid_arg() {
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}

#[test]
fn test_repeated_multiple() {
    new_ucmd!()
        .args(&["-aa", "-a", "foo"])
        .succeeds()
        .stdout_is("foo\n");
}

#[test]
fn test_repeated_multiple_many() {
    new_ucmd!()
        .args(&["-aa", "-a", "1/foo", "q/bar", "x/y/baz"])
        .succeeds()
        .stdout_is("foo\nbar\nbaz\n");
}

#[test]
fn test_repeated_suffix_last() {
    new_ucmd!()
        .args(&["-s", ".h", "-s", ".c", "foo.c"])
        .succeeds()
        .stdout_is("foo\n");
}

#[test]
fn test_repeated_suffix_not_first() {
    new_ucmd!()
        .args(&["-s", ".h", "-s", ".c", "foo.h"])
        .succeeds()
        .stdout_is("foo.h\n");
}

#[test]
fn test_repeated_suffix_multiple() {
    new_ucmd!()
        .args(&["-as", ".h", "-a", "-s", ".c", "foo.c", "bar.c", "bar.h"])
        .succeeds()
        .stdout_is("foo\nbar\nbar.h\n");
}

#[test]
fn test_repeated_zero() {
    new_ucmd!()
        .args(&["-zz", "-z", "foo/bar"])
        .succeeds()
        .stdout_is("bar\0");
}

#[test]
fn test_zero_does_not_imply_multiple() {
    new_ucmd!()
        .args(&["-z", "foo.c", "c"])
        .succeeds()
        .stdout_is("foo.\0");
}

#[test]
fn test_suffix_implies_multiple() {
    new_ucmd!()
        .args(&["-s", ".c", "foo.c", "o.c"])
        .succeeds()
        .stdout_is("foo\no\n");
}

#[test]
fn test_emoji_handling() {
    new_ucmd!()
        .arg("/path/to/🦀.txt")
        .succeeds()
        .stdout_only("🦀.txt\n");

    new_ucmd!()
        .arg("/🌍/path/to/🚀.exe")
        .succeeds()
        .stdout_only("🚀.exe\n");

    new_ucmd!()
        .args(&["/path/to/file🎯.emoji", ".emoji"])
        .succeeds()
        .stdout_only("file🎯\n");
}
