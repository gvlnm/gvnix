// upstream: tests/by-util/test_basenc.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2): copied with the `uutests` imports
//! changed to `gvnix_test` and nothing else changed, except where a `// gvnix:` comment marks
//! an adaptation. Every one of the 37 tests is ported; see UPSTREAM.md, which records the
//! ones whose answer GNU coreutils 9.4 gives differently and why.
//!
//! `basenc` is a case where upstream and the pinned GNU answer differently, so a verbatim
//! port would assert upstream's answer. The classes of difference, all measured with
//! `cargo xtask gnu-run basenc -- …`:
//!
//!   * upstream autopads a short base32/base32hex quantum at end of input (`MFRGG` →
//!     `abc`); GNU ends the stream inside a window, which is `invalid input` with nothing
//!     written (`lib/base32.c`: `decode_8` needs eight characters);
//!   * upstream decodes lower-case base16; GNU's `isbase16` is upper case only, so the
//!     lower-case letters are garbage — without `-i` the decodable prefix stays written
//!     and the exit is 1, with `-i` they are dropped;
//!   * the wording: `invalid input` without `error: `, and the version banner.
//!
//! Run with `cargo xtask uutils-tests basenc`.

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

// spell-checker:ignore (encodings) lsbf msbf autopad MFRGG MFRGGZDF abcdeabc baddecode
// CPNMUO endswith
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
            &Regex::new(r"^basenc \(gvnix, GNU coreutils compatible\) \d+(\.\d+)+\n").unwrap(),
        );
}

#[test]
fn test_z85_not_padded_decode() {
    // The z85 crate deviates from the standard in some cases; we have to catch those
    // gvnix: GNU's wording, without upstream's `error: `.
    new_ucmd!()
        .args(&["--z85", "-d"])
        .pipe_in("##########")
        .fails_with_code(1)
        .stderr_only("basenc: invalid input\n");
}

#[test]
fn test_z85_not_padded_encode() {
    // The z85 crate deviates from the standard in some cases; we have to catch those
    // gvnix: GNU's wording, without upstream's `error: `.
    new_ucmd!()
        .args(&["--z85"])
        .pipe_in("123")
        .fails_with_code(1)
        .stderr_only("basenc: invalid input (length must be multiple of 4 characters)\n");
}

#[test]
fn test_invalid_input() {
    // gvnix: the read-error branches that are not ours (Windows, WASI) are dropped; the
    // directory operand is the Linux case, and GNU and gvnix agree on its wording.
    let cmd = new_ucmd!().args(&["--base32", "."]).fails_with_code(1);
    cmd.stderr_only("basenc: read error: Is a directory\n");
}

#[test]
fn test_base64() {
    new_ucmd!()
        .arg("--base64")
        .pipe_in("to>be?")
        .succeeds()
        .stdout_only("dG8+YmU/\n");
}

#[test]
fn test_base64_decode() {
    new_ucmd!()
        .args(&["--base64", "-d"])
        .pipe_in("dG8+YmU/")
        .succeeds()
        .stdout_only("to>be?");
}

#[test]
fn test_base64url() {
    new_ucmd!()
        .arg("--base64url")
        .pipe_in("to>be?")
        .succeeds()
        .stdout_only("dG8-YmU_\n");
}

#[test]
fn test_base64url_decode() {
    new_ucmd!()
        .args(&["--base64url", "-d"])
        .pipe_in("dG8-YmU_")
        .succeeds()
        .stdout_only("to>be?");
}

#[test]
fn test_base32() {
    new_ucmd!()
        .arg("--base32")
        .pipe_in("nice>base?")
        .succeeds()
        .stdout_only("NZUWGZJ6MJQXGZJ7\n"); // spell-checker:disable-line
}

#[test]
fn test_base32_decode() {
    new_ucmd!()
        .args(&["--base32", "-d"])
        .pipe_in("NZUWGZJ6MJQXGZJ7") // spell-checker:disable-line
        .succeeds()
        .stdout_only("nice>base?");
}

#[test]
fn test_base32hex() {
    new_ucmd!()
        .arg("--base32hex")
        .pipe_in("nice>base?")
        .succeeds()
        .stdout_only("DPKM6P9UC9GN6P9V\n"); // spell-checker:disable-line
}

#[test]
fn test_base32hex_decode() {
    new_ucmd!()
        .args(&["--base32hex", "-d"])
        .pipe_in("DPKM6P9UC9GN6P9V") // spell-checker:disable-line
        .succeeds()
        .stdout_only("nice>base?");
}

#[test]
fn test_base32_autopad_short_quantum() {
    // gvnix: upstream autopads the short quantum and succeeds; GNU ends the stream inside
    // an eight-character window, which `decode_8` refuses: nothing is written and the
    // exit is 1 (measured: `printf 'MFRGG' | basenc -d --base32`).
    new_ucmd!()
        .args(&["--base32", "--decode"])
        .pipe_in("MFRGG")
        .fails_with_code(1)
        .no_stdout()
        .stderr_only("basenc: invalid input\n");
}

#[test]
fn test_base32_autopad_multiline_stream() {
    // gvnix: as above — the complete window decodes and is written, the five characters
    // after the newline are a partial window at end of input, which GNU refuses.
    new_ucmd!()
        .args(&["--base32", "--decode"])
        .pipe_in("MFRGGZDF\nMFRGG")
        .fails_with_code(1)
        .stdout_is("abcde")
        // gvnix: as in `test_base16_decode_lowercase`, the streams are asserted apart.
        .stderr_is("basenc: invalid input\n");
}

#[test]
fn test_base32_baddecode_keeps_prefix() {
    new_ucmd!()
        .args(&["--base32", "--decode"])
        .pipe_in("MFRGGZDF=")
        .fails_with_code(1)
        .stdout_is("abcde")
        // gvnix: GNU's wording, without upstream's `error: `.
        .stderr_is("basenc: invalid input\n");
}

#[test]
fn test_base32hex_autopad_short_quantum() {
    // gvnix: as `test_base32_autopad_short_quantum` — GNU writes nothing for a partial
    // window at end of input (measured: `printf 'C5H66' | basenc -d --base32hex`).
    new_ucmd!()
        .args(&["--base32hex", "--decode"])
        .pipe_in("C5H66")
        .fails_with_code(1)
        .no_stdout()
        .stderr_only("basenc: invalid input\n");
}

#[test]
fn test_base32hex_rejects_trailing_garbage() {
    // GNU and upstream agree here: the eight-character window decodes, the ninth
    // character is a partial window at end of input.
    new_ucmd!()
        .args(&["--base32hex", "-d"])
        .pipe_in("VNC0FKD5W")
        .fails_with_code(1)
        .stdout_is_bytes(b"\xFD\xD8\x07\xD1\xA5")
        // gvnix: GNU's wording, without upstream's `error: `.
        .stderr_is("basenc: invalid input\n");
}

#[test]
fn test_base32hex_truncated_block_keeps_prefix() {
    // gvnix: upstream autopads the six characters and writes `foo`; GNU writes nothing —
    // six characters never fill a window (measured: `printf 'CPNMUO' | basenc -d
    // --base32hex`). The test's name is exactly what GNU refuses.
    new_ucmd!()
        .args(&["--base32hex", "-d"])
        .pipe_in("CPNMUO")
        .fails_with_code(1)
        .no_stdout()
        .stderr_only("basenc: invalid input\n");
}

#[test]
fn test_base16() {
    new_ucmd!()
        .arg("--base16")
        .pipe_in("Hello, World!")
        .succeeds()
        .stdout_only("48656C6C6F2C20576F726C6421\n");
}

#[test]
fn test_base16_decode() {
    new_ucmd!()
        .args(&["--base16", "-d"])
        .pipe_in("48656C6C6F2C20576F726C6421")
        .succeeds()
        .stdout_only("Hello, World!");
}

#[test]
fn test_base16_decode_lowercase() {
    // gvnix: upstream accepts lower-case base16; GNU's `isbase16` is upper case only, so
    // the `c` at the third byte is garbage: the decodable prefix `He` stays written and
    // the exit is 1 (measured).
    new_ucmd!()
        .args(&["--base16", "-d"])
        .pipe_in("48656c6c6f2c20576f726c6421")
        .fails_with_code(1)
        .stdout_is("He")
        // gvnix: `stderr_only` demands an empty stdout, which is exactly what GNU does
        // *not* give here, so the two streams are asserted apart.
        .stderr_is("basenc: invalid input\n");
}

#[test]
fn test_base16_decode_and_ignore_garbage_lowercase() {
    // gvnix: with `-i` the compaction keeps `isbase16(c) || c == '='` — the lower-case
    // letters are dropped and what remains decodes (measured: `Hefb Wg&d!`, exit 0).
    // Upstream instead treats the whole lower-case string as base16.
    new_ucmd!()
        .args(&["--base16", "-d", "-i"])
        .pipe_in("48656c6c6f2c20576f726c6421")
        .succeeds()
        .stdout_only("Hefb Wg&d!");
}

#[test]
fn test_base2msbf() {
    new_ucmd!()
        .arg("--base2msbf")
        .pipe_in("msbf")
        .succeeds()
        .stdout_only("01101101011100110110001001100110\n");
}

#[test]
fn test_base2msbf_decode() {
    new_ucmd!()
        .args(&["--base2msbf", "-d"])
        .pipe_in("01101101011100110110001001100110")
        .succeeds()
        .stdout_only("msbf");
}

#[test]
fn test_base2lsbf() {
    new_ucmd!()
        .arg("--base2lsbf")
        .pipe_in("lsbf")
        .succeeds()
        .stdout_only("00110110110011100100011001100110\n");
}

#[test]
fn test_base2lsbf_decode() {
    new_ucmd!()
        .args(&["--base2lsbf", "-d"])
        .pipe_in("00110110110011100100011001100110")
        .succeeds()
        .stdout_only("lsbf");
}

#[test]
fn test_z85_decode() {
    new_ucmd!()
        .args(&["--z85", "-d"])
        .pipe_in("nm=QNz.92jz/PV8")
        .succeeds()
        .stdout_only("Hello, World");
}

#[test]
fn test_base58() {
    new_ucmd!()
        .arg("--base58")
        .pipe_in("Hello, World!")
        .succeeds()
        .stdout_only("72k1xXWG59fYdzSNoA\n");
}

#[test]
fn test_base58_decode() {
    new_ucmd!()
        .args(&["--base58", "-d"])
        .pipe_in("72k1xXWG59fYdzSNoA")
        .succeeds()
        .stdout_only("Hello, World!");
}

#[test]
fn test_base58_large_file_no_chunking() {
    // Regression test: base58 must process entire input as one big integer,
    // not in 1024-byte chunks. This test ensures files >1024 bytes work correctly.
    let (at, mut ucmd) = at_and_ucmd!();
    let filename = "large_file.txt";

    // spell-checker:disable
    let input = "Lorem ipsum dolor sit amet, consectetur adipiscing elit. ".repeat(50);
    // spell-checker:enable
    at.write(filename, &input);

    let result = ucmd.arg("--base58").arg(filename).succeeds();
    let encoded = result.stdout_str();

    // Verify the output ends with the expected suffix (matches GNU basenc output)
    // spell-checker:disable
    assert!(
        encoded
            .trim_end()
            .ends_with("ZNRRacEnhrY83ZEYkpwWVZNFK5DFRasr\nw693NsNGtiQ9fYAj")
    );
    // spell-checker:enable
}

#[test]
fn test_choose_last_encoding_base64() {
    new_ucmd!()
        .args(&[
            "--base2msbf",
            "--base2lsbf",
            "--base64url",
            "--base32hex",
            "--base32",
            "--base16",
            "--z85",
            "--base64",
        ])
        .pipe_in("Hello, World!")
        .succeeds()
        .stdout_only("SGVsbG8sIFdvcmxkIQ==\n"); // spell-checker:disable-line
}

#[test]
fn test_choose_last_encoding_base2lsbf() {
    new_ucmd!()
        .args(&[
            "--base64url",
            "--base16",
            "--base2msbf",
            "--base32",
            "--base64",
            "--z85",
            "--base32hex",
            "--base2lsbf",
        ])
        .pipe_in("lsbf")
        .succeeds()
        .stdout_only("00110110110011100100011001100110\n");
}

#[test]
fn test_choose_last_encoding_base58() {
    new_ucmd!()
        .args(&["--base64", "--base32", "--base16", "--z85", "--base58"])
        .pipe_in("Hello!")
        .succeeds()
        .stdout_only("d3yC1LKr\n");
}

#[test]
fn test_base32_decode_repeated() {
    // The last encoding option wins (`--base32`), `-w` is a no-op while decoding, and
    // `--ignore` is GNU's unique prefix of `--ignore-garbage`.
    new_ucmd!()
        .args(&[
            "--ignore",
            "--wrap=80",
            "--base32hex",
            "--z85",
            "--ignore",
            "--decode",
            "--z85",
            "--base32",
            "-w",
            "10",
        ])
        .pipe_in("NZUWGZJ6MJQXGZJ7") // spell-checker:disable-line
        .succeeds()
        .stdout_only("nice>base?");
}

// The restriction that input length has to be divisible by 4 only applies to data being encoded with Z85, not to the
// decoding of Z85-encoded data
#[test]
fn test_z85_length_check() {
    new_ucmd!()
        .args(&["--decode", "--z85"])
        // Input has length 10, not divisible by 4
        // spell-checker:disable-next-line
        .pipe_in("f!$Kwh8WxM")
        .succeeds()
        .stdout_only("12345678");
}

#[test]
fn test_file() {
    let (at, mut ucmd) = at_and_ucmd!();
    let filename = "file";

    at.write(filename, "foo");

    ucmd.arg(filename)
        .arg("--base64")
        .succeeds()
        .stdout_is("Zm9v\n");
}

#[test]
#[cfg(target_os = "linux")]
#[cfg_attr(wasi_runner, ignore = "WASI: argv/filenames must be valid UTF-8")]
fn test_file_with_non_utf8_name() {
    use std::os::unix::ffi::OsStringExt;
    let (at, mut ucmd) = at_and_ucmd!();

    let filename = std::ffi::OsString::from_vec(vec![0xFF, 0xFE]);
    std::fs::write(at.plus(&filename), b"foo").unwrap();

    ucmd.arg(filename)
        .arg("--base64")
        .succeeds()
        .stdout_is("Zm9v\n");
}
