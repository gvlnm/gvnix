// upstream: tests/by-util/test_base64.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2): copied with the `uutests` imports
//! changed to `gvnix_test` and nothing else changed, except where a `// gvnix:` comment marks
//! an adaptation. Every test for an in-scope flag is ported; there is no excluded test —
//! see UPSTREAM.md, which records the seven that needed a change and why.
//!
//! `base64` is a case where upstream and the pinned GNU coreutils 9.4 answer differently,
//! so a verbatim port would assert upstream's answer. The three classes of difference, all
//! measured with `cargo xtask gnu-run base64 -- …` and all listed in UPSTREAM.md "Upstream
//! differences found":
//!
//!   * a truncated final group is decoded *and then* an error (`aQ` prints `i` and reports
//!     `invalid input`, exit 1); upstream succeeds;
//!   * the wording: `invalid input` without `error: `, and ‘quoted’ operands;
//!   * options GNU 9.4 does not have (`-D`), and clap's own message where glibc has one.
//!
//! Run with `cargo xtask uutils-tests base64`.

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

// spell-checker:ignore unpadded, QUJD
use gvnix_applet_api::prelude::regex::Regex;
use gvnix_test::{at_and_ucmd, new_ucmd};

#[test]
fn test_version() {
    // gvnix: the banner names gvnix and the applet version, not the uutils crate version —
    // the same adaptation `echo` and `uname` make. What is under test is unchanged:
    // `--version` as the sole argument, output on stdout, exit 0.
    new_ucmd!()
        .arg("--version")
        .succeeds()
        .no_stderr()
        .stdout_matches(
            &Regex::new(r"^base64 \(gvnix, GNU coreutils compatible\) \d+(\.\d+)+\n").unwrap(),
        );
}

#[test]
#[cfg(target_os = "linux")]
#[cfg_attr(wasi_runner, ignore = "WASI: argv/filenames must be valid UTF-8")]
fn test_base64_non_utf8_paths() {
    use std::os::unix::ffi::OsStringExt;
    let (at, mut ucmd) = at_and_ucmd!();

    let filename = std::ffi::OsString::from_vec(vec![0xFF, 0xFE]);
    std::fs::write(at.plus(&filename), b"hello world").unwrap();

    ucmd.arg(&filename)
        .succeeds()
        .stdout_is("aGVsbG8gd29ybGQ=\n");
}

#[test]
fn test_encode() {
    let input = "hello, world!";
    new_ucmd!()
        .pipe_in(input)
        .succeeds()
        .stdout_only("aGVsbG8sIHdvcmxkIQ==\n"); // spell-checker:disable-line

    // Using '-' as our file
    new_ucmd!()
        .arg("-")
        .pipe_in(input)
        .succeeds()
        .stdout_only("aGVsbG8sIHdvcmxkIQ==\n"); // spell-checker:disable-line
}

#[test]
fn test_encode_repeat_flags_later_wrap_10() {
    let input = "hello, world!";
    new_ucmd!()
        .args(&["-ii", "-w15", "-w10"])
        .pipe_in(input)
        .succeeds()
        .stdout_only("aGVsbG8sIH\ndvcmxkIQ==\n"); // spell-checker:disable-line
}

#[test]
fn test_encode_repeat_flags_later_wrap_15() {
    let input = "hello, world!";
    new_ucmd!()
        .args(&["-ii", "-w10", "-w15"])
        .pipe_in(input)
        .succeeds()
        .stdout_only("aGVsbG8sIHdvcmx\nkIQ==\n"); // spell-checker:disable-line
}

#[test]
fn test_decode_short() {
    let input = "aQ";
    // gvnix: GNU decodes what the truncated group gives and *then* reports the input as
    // invalid (`decode_4` in `lib/base64.c`: `if (inlen == 2) return_false;` after writing
    // the one byte), so this fails with exit 1 after the byte. Upstream succeeds.
    new_ucmd!()
        .args(&["--decode"])
        .pipe_in(input)
        .fails_with_code(1)
        // gvnix: `stdout_only` also demands an empty stderr, which is exactly what GNU does
        // *not* give here, so the two streams are asserted apart.
        .stdout_is("i")
        .stderr_is("base64: invalid input\n");
}

#[test]
fn test_multi_lines() {
    for (i, fails) in [("aQ\n\n\n", true), ("a\nQ==\n\n\n", false)] {
        let u = new_ucmd!().args(&["--decode"]).pipe_in(i).run();
        // gvnix: the first input's group is two characters at end of input, which GNU
        // decodes and then refuses; `a\nQ==` is a complete group, which both accept.
        if fails {
            u.code_is(1)
                .stdout_is("i")
                .stderr_is("base64: invalid input\n");
        } else {
            assert!(u.succeeded(), "{i}");
            u.no_stderr();
            u.stdout_only("i");
        }
    }
}

#[test]
fn test_base64_encode_file() {
    new_ucmd!()
        .arg("input-simple.txt")
        .succeeds()
        .stdout_only("SGVsbG8sIFdvcmxkIQo=\n"); // spell-checker:disable-line
}

#[test]
fn test_decode() {
    // gvnix: `-D` is dropped — GNU coreutils 9.4 answers `invalid option -- 'D'` (upstream
    // has it as a visible alias). Pinned by the matrix row `["-D"]`.
    for decode_param in ["-d", "--decode", "--dec"] {
        let input = "aGVsbG8sIHdvcmxkIQ=="; // spell-checker:disable-line
        new_ucmd!()
            .arg(decode_param)
            .pipe_in(input)
            .succeeds()
            .stdout_only("hello, world!");
    }
}

#[test]
fn test_decode_repeat_flags() {
    let input = "aGVsbG8sIHdvcmxkIQ==\n"; // spell-checker:disable-line
    new_ucmd!()
        .args(&["-didiw80", "--wrap=17", "--wrap", "8"]) // spell-checker:disable-line
        .pipe_in(input)
        .succeeds()
        .stdout_only("hello, world!");
}

#[test]
fn test_decode_padded_block_followed_by_unpadded_tail() {
    // gvnix: as upstream for the bytes, and not for the status: the tail is a two-character
    // group at end of input, which GNU decodes and then refuses.
    new_ucmd!()
        .arg("--decode")
        .pipe_in("MTIzNA==MTIzNA")
        .fails_with_code(1)
        .stdout_is("12341234")
        .stderr_is("base64: invalid input\n");
}

#[test]
fn test_decode_padded_block_followed_by_aligned_tail() {
    new_ucmd!()
        .arg("--decode")
        .pipe_in("MTIzNA==QUJD")
        .succeeds()
        .stdout_only("1234ABC");
}

#[test]
fn test_decode_unpadded_stream_without_equals() {
    // gvnix: the name says it — upstream decodes an unpadded stream and is satisfied. GNU
    // ends the stream inside a group, which is `invalid input` after the bytes it could
    // decode (`printf 'MTIzNA' | base64 -d` in the reference: `1234`, exit 1).
    new_ucmd!()
        .arg("--decode")
        .pipe_in("MTIzNA")
        .fails_with_code(1)
        .stdout_is("1234")
        .stderr_is("base64: invalid input\n");
}

#[test]
fn test_garbage() {
    let input = "aGVsbG8sIHdvcmxkIQ==\0"; // spell-checker:disable-line
    // gvnix: the NUL is the fourth character of its own group, so it is a group GNU can
    // decode none of: nothing more is written, `invalid input` is reported without
    // upstream's `error: `, and exit is 1.
    new_ucmd!()
        .arg("-d")
        .pipe_in(input)
        .fails_with_code(1)
        .stdout_is("hello, world!") // spell-checker:disable-line
        .stderr_is("base64: invalid input\n");
}

#[test]
fn test_ignore_garbage() {
    for ignore_garbage_param in ["-i", "--ignore-garbage", "--ig"] {
        let input = "aGVsbG8sIHdvcmxkIQ==\0"; // spell-checker:disable-line
        new_ucmd!()
            .arg("-d")
            .arg(ignore_garbage_param)
            .pipe_in(input)
            .succeeds()
            .stdout_only("hello, world!");
    }
}

#[test]
fn test_wrap() {
    for wrap_param in ["-w", "--wrap", "--wr"] {
        let input = "The quick brown fox jumps over the lazy dog.";
        new_ucmd!()
            .arg(wrap_param)
            .arg("20")
            .pipe_in(input)
            .succeeds()
            // spell-checker:disable-next-line
            .stdout_only("VGhlIHF1aWNrIGJyb3du\nIGZveCBqdW1wcyBvdmVy\nIHRoZSBsYXp5IGRvZy4=\n");
    }
    let input = "hello, world";
    new_ucmd!()
        .args(&["--wrap", "0"])
        .pipe_in(input)
        .succeeds()
        .stdout_only("aGVsbG8sIHdvcmxk"); // spell-checker:disable-line
    new_ucmd!()
        .args(&["--wrap", "30"])
        .pipe_in(input)
        .succeeds()
        .stdout_only("aGVsbG8sIHdvcmxk\n"); // spell-checker:disable-line
}

#[test]
fn test_wrap_no_arg() {
    for (wrap_param, want) in [
        // gvnix: glibc's wording, which the core produces from the option table (04 §2),
        // not clap's "a value is required for …".
        ("-w", "option requires an argument -- 'w'"),
        ("--wrap", "option '--wrap' requires an argument"),
    ] {
        new_ucmd!()
            .arg(wrap_param)
            .fails_with_code(1)
            .no_stdout()
            .stderr_only(format!(
                "base64: {want}\nTry 'base64 --help' for more information.\n"
            ));
    }
}

#[test]
fn test_wrap_bad_arg() {
    for wrap_param in ["-w", "--wrap"] {
        // gvnix: ‘b’ — what GNU quotes with in a UTF-8 locale, where upstream's
        // `uucore::display::Quotable` gives 'b'.
        new_ucmd!()
            .arg(wrap_param)
            .arg("b")
            .fails_with_code(1)
            .no_stdout()
            .stderr_only("base64: invalid wrap size: \u{2018}b\u{2019}\n");
    }
}

#[test]
fn test_base64_extra_operand() {
    // Expect a failure when multiple files are specified.
    // gvnix: the operand is quoted the way GNU does it, which is what `usage_error`
    // otherwise wraps in its own message.
    new_ucmd!()
        .arg("a.txt")
        .arg("b.txt")
        .fails()
        .usage_error("extra operand \u{2018}b.txt\u{2019}");
}

#[test]
fn test_base64_file_not_found() {
    new_ucmd!()
        .arg("a.txt")
        .fails()
        .stderr_only("base64: a.txt: No such file or directory\n");
}

#[test]
fn test_no_repeated_trailing_newline() {
    new_ucmd!()
        .args(&["--wrap", "10", "--", "-"])
        .pipe_in("The quick brown fox jumps over the lazy dog.")
        .succeeds()
        .stdout_only(
            // cSpell:disable
            "\
VGhlIHF1aW
NrIGJyb3du
IGZveCBqdW
1wcyBvdmVy
IHRoZSBsYX
p5IGRvZy4=
",
            // cSpell:enable
        );
}

#[test]
fn test_wrap_default() {
    const PIPE_IN: &str = "The quick brown fox jumps over the lazy dog. The quick brown fox jumps over the lazy dog. The quick brown fox jumps over the lazy dog.";

    new_ucmd!()
        .args(&["--", "-"])
        .pipe_in(PIPE_IN)
        .succeeds()
        .stdout_only(
            // cSpell:disable
            "\
VGhlIHF1aWNrIGJyb3duIGZveCBqdW1wcyBvdmVyIHRoZSBsYXp5IGRvZy4gVGhlIHF1aWNrIGJy
b3duIGZveCBqdW1wcyBvdmVyIHRoZSBsYXp5IGRvZy4gVGhlIHF1aWNrIGJyb3duIGZveCBqdW1w
cyBvdmVyIHRoZSBsYXp5IGRvZy4=
",
            // cSpell:enable
        );
}

#[test]
#[cfg(all(target_os = "linux", not(target_env = "musl")))]
#[cfg_attr(wasi_runner, ignore = "WASI sandbox: host paths not visible")]
fn test_read_error() {
    new_ucmd!()
        .arg("/proc/self/mem")
        .fails()
        .stderr_only("base64: read error: Input/output error\n");
}

#[test]
#[cfg(unix)]
fn test_base64_file_with_trailing_slash() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.write("a", "b");

    ucmd.arg("a/")
        .fails()
        .stderr_only("base64: a/: Not a directory\n");
}
