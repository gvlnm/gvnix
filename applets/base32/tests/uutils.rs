// upstream: tests/by-util/test_base32.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2): copied with the `uutests` imports
//! changed to `gvnix_test` and nothing else changed, except where a `// gvnix:` comment marks
//! an adaptation. Every one of the 16 upstream tests is ported; there is no excluded test —
//! see UPSTREAM.md, which records the ones that needed a change and why.
//!
//! `base32` is a case where upstream and the pinned GNU coreutils 9.4 answer differently,
//! so a verbatim port would assert upstream's answer. The classes of difference, all
//! measured with `cargo xtask gnu-run base32 -- …` and all listed in UPSTREAM.md
//! "Upstream differences found":
//!
//!   * the wording: `invalid input` without upstream's `error: `, and ‘quoted’ operands;
//!   * options GNU 9.4 does not have (`-D`), and glibc's wording where clap has one;
//!   * the input of `test_garbage` is a base64 string, and lowercase is not in the base32
//!     alphabet at all (`B32()` in `lib/base32.c`), so GNU refuses it before any byte.
//!
//! Run with `cargo xtask uutils-tests base32`.

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

// spell-checker:ignore ucmd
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
            &Regex::new(r"^base32 \(gvnix, GNU coreutils compatible\) \d+(\.\d+)+\n").unwrap(),
        );
}

#[test]
fn test_encode() {
    let input = "Hello, World!";
    new_ucmd!()
        .pipe_in(input)
        .succeeds()
        .stdout_only("JBSWY3DPFQQFO33SNRSCC===\n"); // spell-checker:disable-line

    // Using '-' as our file
    new_ucmd!()
        .arg("-")
        .pipe_in(input)
        .succeeds()
        .stdout_only("JBSWY3DPFQQFO33SNRSCC===\n"); // spell-checker:disable-line
}

#[test]
fn test_encode_repeat_flags_later_wrap_10() {
    let input = "Hello, World!\n";
    new_ucmd!()
        .args(&["-ii", "-w17", "-w10"])
        .pipe_in(input)
        .succeeds()
        .stdout_only("JBSWY3DPFQ\nQFO33SNRSC\nCCQ=\n"); // spell-checker:disable-line
}

#[test]
fn test_encode_repeat_flags_later_wrap_17() {
    let input = "Hello, World!\n";
    new_ucmd!()
        .args(&["-ii", "-w10", "-w17"])
        .pipe_in(input)
        .succeeds()
        .stdout_only("JBSWY3DPFQQFO33SN\nRSCCCQ=\n"); // spell-checker:disable-line
}

#[test]
fn test_base32_encode_file() {
    new_ucmd!()
        .arg("input-simple.txt")
        .succeeds()
        .stdout_only("JBSWY3DPFQQFO33SNRSCCCQ=\n"); // spell-checker:disable-line
}

#[test]
fn test_decode() {
    // gvnix: `-D` is dropped — GNU coreutils 9.4 answers `invalid option -- 'D'` (upstream
    // has it as a visible alias). Pinned by the matrix row `["-D"]`.
    for decode_param in ["-d", "--decode", "--dec"] {
        let input = "JBSWY3DPFQQFO33SNRSCC===\n"; // spell-checker:disable-line
        new_ucmd!()
            .arg(decode_param)
            .pipe_in(input)
            .succeeds()
            .stdout_only("Hello, World!");
    }
}

#[test]
fn test_decode_repeat_flags() {
    let input = "JBSWY3DPFQQFO33SNRSCC===\n"; // spell-checker:disable-line
    new_ucmd!()
        .args(&["-didiw80", "--wrap=17", "--wrap", "8"]) // spell-checker:disable-line
        .pipe_in(input)
        .succeeds()
        .stdout_only("Hello, World!");
}

#[test]
fn test_garbage() {
    let input = "aGVsbG8sIHdvcmxkIQ==\0"; // spell-checker:disable-line
    // gvnix: this is a base64 string, and lowercase is not in the base32 alphabet at all
    // (`B32()` in `lib/base32.c` has no lowercase entries), so GNU refuses the very first
    // character: nothing more is written, `invalid input` is reported without upstream's
    // `error: `, and exit is 1. Upstream's expectation (an error after the input) is what
    // its base64-shaped alphabet would accept.
    new_ucmd!()
        .arg("-d")
        .pipe_in(input)
        .fails_with_code(1)
        .no_stdout()
        .stderr_only("base32: invalid input\n");
}

#[test]
fn test_ignore_garbage() {
    for ignore_garbage_param in ["-i", "--ignore-garbage", "--ig"] {
        let input = "JBSWY\x013DPFQ\x02QFO33SNRSCC===\n"; // spell-checker:disable-line
        new_ucmd!()
            .arg("-d")
            .arg(ignore_garbage_param)
            .pipe_in(input)
            .succeeds()
            .stdout_only("Hello, World!");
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
            .stdout_only(
                // spell-checker:disable-next-line
                "KRUGKIDROVUWG2ZAMJZG\n653OEBTG66BANJ2W24DT\nEBXXMZLSEB2GQZJANRQX\nU6JAMRXWOLQ=\n",
            );
    }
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
                "base32: {want}\nTry 'base32 --help' for more information.\n"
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
            .stderr_only("base32: invalid wrap size: \u{2018}b\u{2019}\n");
    }
}

#[test]
fn test_base32_extra_operand() {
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
fn test_base32_file_not_found() {
    new_ucmd!()
        .arg("a.txt")
        .fails()
        .stderr_only("base32: a.txt: No such file or directory\n");
}

#[test]
fn test_encode_large_input_is_buffered() {
    let input = "A".repeat(6000);
    new_ucmd!()
        .pipe_in(input)
        .succeeds()
        .stdout_contains("BIFAUCQK"); // spell-checker:disable-line
}

#[test]
#[cfg(unix)]
fn test_base32_file_with_trailing_slash() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.write("a", "b");

    ucmd.arg("a/")
        .fails()
        .stderr_only("base32: a/: Not a directory\n");
}
