// upstream: tests/by-util/test_od.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// spell-checker:ignore abcdefghijklmnopqrstuvwxyz Anone fdbb littl bfloat
//
// gvnix: ported per 08 §4 step 9.2. Upstream test names and bodies are kept
// verbatim; the only changes are the `uutests` -> `gvnix_test` imports, dropping
// the WASM-only `cfg_attr(wasi_runner, …)` lines, and the deviations marked
// `// gvnix:` below — each proven against GNU coreutils 9.4 with
// `cargo xtask gnu-run od -- …`. Four upstream tests are not ported; see
// UPSTREAM.md ("Excluded upstream tests"): the three `feat_diagnostics` snippet
// tests (gvnix's od prints plain messages only) and
// `test_traditional_offset_overflow_diagnosed` (uutils' ERANGE diagnostic; GNU
// 9.4 treats the overflowing operand as a filename).

#[cfg(unix)]
use std::io::Read;
#[cfg(target_os = "linux")]
use std::path::Path;

use gvnix_test::util::TestScenario;
use gvnix_test::{at_and_ucmd, new_ucmd, util_name};

/// gvnix: local stand-in for the `unindent` crate, which is not a gvnix-test
/// dependency and cannot be added without a Cargo.lock change. Same transform
/// upstream relies on: drop leading/trailing blank lines, strip the common
/// leading whitespace, and terminate every line (so the result ends in `\n`).
fn unindent(s: &str) -> String {
    let mut lines: Vec<&str> = s.lines().collect();
    while lines.first().is_some_and(|l| l.trim().is_empty()) {
        lines.remove(0);
    }
    while lines.last().is_some_and(|l| l.trim().is_empty()) {
        lines.pop();
    }
    let indent = lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.len() - l.trim_start().len())
        .min()
        .unwrap_or(0);
    let mut out = String::new();
    for l in lines {
        let stripped = if l.trim().is_empty() {
            l.trim_start()
        } else {
            &l[indent.min(l.len())..]
        };
        out.push_str(stripped);
        out.push('\n');
    }
    out
}

// octal dump of 'abcdefghijklmnopqrstuvwxyz\n'
static ALPHA_OUT: &str = "
        0000000 061141 062143 063145 064147 065151 066153 067155 070157
        0000020 071161 072163 073165 074167 075171 000012
        0000033
        ";

fn run_skip_across_inputs(files: &[(&str, &str)], skip: u64, expected: &str) {
    let (at, mut ucmd) = at_and_ucmd!();
    for (name, contents) in files {
        at.write(name, contents);
    }

    ucmd.arg("-c").arg("-j").arg(skip.to_string()).arg("-An");

    for (name, _) in files {
        ucmd.arg(name);
    }

    ucmd.succeeds().stdout_only(expected);
}

#[test]
fn test_invalid_arg() {
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}

// Test that od can read one file and dump with default format
#[test]
fn test_file() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    at.write("test", "abcdefghijklmnopqrstuvwxyz\n");

    for arg in ["--endian=little", "--endian=littl", "--endian=l"] {
        scene
            .ucmd()
            .arg(arg)
            .arg("test")
            .succeeds()
            .stdout_only(unindent(ALPHA_OUT));
    }

    // Ensure that default format matches `-t o2`, and that `-t` does not absorb file argument
    scene
        .ucmd()
        .arg("--endian=little")
        .arg("-t")
        .arg("o2")
        .arg("test")
        .succeeds()
        .stdout_only(unindent(ALPHA_OUT));
}

// Test that od can read 2 files and concatenate the contents
#[test]
fn test_two_files() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.write("test1", "abcdefghijklmnop");
    at.write("test2", "qrstuvwxyz\n"); // spell-checker:disable-line
    ucmd.arg("--endian=little")
        .arg("test1")
        .arg("test2")
        .succeeds()
        .stdout_only(unindent(ALPHA_OUT));
}

// Test that od gives non-0 exit val for filename that doesn't exist.
#[test]
fn test_non_existing_file() {
    new_ucmd!().arg("non_existing_file").fails();
}

// Test that od reads from stdin instead of a file
#[test]
fn test_from_stdin() {
    let input = "abcdefghijklmnopqrstuvwxyz\n";
    new_ucmd!()
        .arg("--endian=little")
        .run_piped_stdin(input.as_bytes())
        .success()
        .stdout_only(unindent(ALPHA_OUT));
}

// Test that od reads from stdin and also from files
#[test]
fn test_from_mixed() {
    let (at, mut ucmd) = at_and_ucmd!();
    // spell-checker:disable-next-line
    let (data1, data2, data3) = ("abcdefg", "hijklmnop", "qrstuvwxyz\n");
    at.write("test-1", data1);
    at.write("test-3", data3);

    ucmd.arg("--endian=little")
        .arg("test-1")
        .arg("-")
        .arg("test-3")
        .run_piped_stdin(data2.as_bytes())
        .success()
        .stdout_only(unindent(ALPHA_OUT));
}

#[test]
fn test_multiple_formats() {
    let input = "abcdefghijklmnopqrstuvwxyz\n";
    new_ucmd!()
        .arg("-c")
        .arg("-b")
        .run_piped_stdin(input.as_bytes())
        .success()
        .stdout_only(unindent(
            "
            0000000   a   b   c   d   e   f   g   h   i   j   k   l   m   n   o   p
                    141 142 143 144 145 146 147 150 151 152 153 154 155 156 157 160
            0000020   q   r   s   t   u   v   w   x   y   z  \\n
                    161 162 163 164 165 166 167 170 171 172 012
            0000033
            ",
        ));
}

#[test]
fn test_dec() {
    // spell-checker:ignore (words) 0xffu8 xffu
    let input = [
        0u8, 0u8, 1u8, 0u8, 2u8, 0u8, 3u8, 0u8, 0xffu8, 0x7fu8, 0x00u8, 0x80u8, 0x01u8, 0x80u8,
    ];
    let expected_output = unindent(
        "
            0000000      0      1      2      3  32767 -32768 -32767
            0000016
            ",
    );
    new_ucmd!()
        .arg("--endian=little")
        .arg("-s")
        .run_piped_stdin(&input[..])
        .success()
        .stdout_only(expected_output);
}

#[test]
fn test_hex16() {
    let input: [u8; 9] = [0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef, 0xff];
    // spell-checker:disable
    let expected_output = unindent(
        "
            0000000 2301 6745 ab89 efcd 00ff
            0000011
            ",
    );
    // spell-checker:enable
    new_ucmd!()
        .arg("--endian=little")
        .arg("-x")
        .run_piped_stdin(&input[..])
        .success()
        .stdout_only(expected_output);
}

#[test]
fn test_hex32() {
    let input: [u8; 9] = [0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef, 0xff];
    let expected_output = unindent(
        "
            0000000 67452301 efcdab89 000000ff
            0000011
            ",
    );
    new_ucmd!()
        .arg("--endian=little")
        .arg("-X")
        .run_piped_stdin(&input[..])
        .success()
        .stdout_only(expected_output);
}

// Regression: 16-bit IEEE half should print with canonical precision (no spurious digits)
// gvnix: GNU 9.4 has no 2-byte floating-point type on x86_64 Linux and rejects `-tfH`
// outright: `od: invalid character 'H' in type string 'fH'`, exit 1 (measured byte for
// byte with `cargo xtask gnu-run od -- -tfH`). uutils extends `-t f` with H/B/2 sizes;
// the reference wins, so the port asserts GNU's rejection instead of the conversion.
#[test]
fn test_float16_compact() {
    // gvnix: the error is reported before any input is read, so no stdin is piped
    // (upstream's input fed the conversion that never happens).
    new_ucmd!()
        .arg("--endian=big")
        .arg("-An")
        .arg("-tfH")
        .fails_with_code(1)
        .stderr_only("od: invalid character 'H' in type string ‘fH’\n");
}

// Regression: 16-bit bfloat should print with canonical precision (no spurious digits)
// gvnix: GNU 9.4 has no bfloat16 type either and rejects `-tfB` outright:
// `od: invalid character 'B' in type string 'fB'`, exit 1 (measured byte for byte
// with `cargo xtask gnu-run od -- -tfB`). uutils extends `-t f` with H/B/2 sizes;
// the reference wins, so the port asserts GNU's rejection instead of the conversion.
#[test]
fn test_bfloat16_compact() {
    // gvnix: the error is reported before any input is read, so no stdin is piped
    // (upstream's input fed the conversion that never happens).
    new_ucmd!()
        .arg("--endian=big")
        .arg("-An")
        .arg("-tfB")
        .fails_with_code(1)
        .stderr_only("od: invalid character 'B' in type string ‘fB’\n");
}

#[test]
fn test_tf_default_is_double() {
    let input: [u8; 8] = [0x00, 0x00, 0x80, 0x3f, 0x00, 0x00, 0x00, 0x40];
    let default_output = new_ucmd!()
        .arg("--endian=little")
        .arg("-An")
        .arg("-tf")
        .run_piped_stdin(&input[..])
        .success()
        .stdout_str()
        .to_string();

    let explicit_double_output = new_ucmd!()
        .arg("--endian=little")
        .arg("-An")
        .arg("-tfD")
        .run_piped_stdin(&input[..])
        .success()
        .stdout_str()
        .to_string();

    let explicit_float_output = new_ucmd!()
        .arg("--endian=little")
        .arg("-An")
        .arg("-tfF")
        .run_piped_stdin(&input[..])
        .success()
        .stdout_str()
        .to_string();

    assert_eq!(default_output, explicit_double_output);
    assert_ne!(default_output, explicit_float_output);
}

#[test]
fn test_tf_explicit_float_still_uses_4_bytes() {
    let input: [u8; 8] = [0x00, 0x00, 0x80, 0x3f, 0x00, 0x00, 0x00, 0x40];
    new_ucmd!()
        .arg("--endian=little")
        .arg("-An")
        .arg("-tfF")
        .run_piped_stdin(&input[..])
        .success()
        .stdout_only("               1               2\n");
}

#[test]
fn test_f16() {
    // gvnix: GNU 9.4 has no 2-byte floating-point type on this system and rejects
    // `-tf2` with one two-line message (od.c:676/810): `od: invalid type string 'f2';`
    // `this system doesn't provide a 2-byte floating point type`, exit 1 (measured
    // byte for byte with `cargo xtask gnu-run od -- -tf2`). uutils converts 2-byte
    // floats; the reference wins, so the port asserts GNU's rejection instead. The
    // error is reported before any input is read, so no stdin is piped (upstream's
    // input fed the conversion that never happens).
    new_ucmd!()
        .arg("--endian=little")
        .arg("-tf2")
        .arg("-w8")
        .fails_with_code(1)
        .stderr_only(
            "od: invalid type string ‘f2’;\nthis system doesn't provide a 2-byte floating point type\n",
        );
}

#[test]
fn test_fh() {
    // gvnix: GNU 9.4 has no half-precision float type and rejects `-tfH`:
    // `od: invalid character 'H' in type string 'fH'`, exit 1 (measured byte for
    // byte with `cargo xtask gnu-run od -- -tfH`). uutils converts `-tfH`; the
    // reference wins, so the port asserts GNU's rejection instead. The error is
    // reported before any input is read, so no stdin is piped (upstream's input
    // fed the conversion that never happens).
    new_ucmd!()
        .arg("--endian=little")
        .arg("-tfH")
        .arg("-w8")
        .fails_with_code(1)
        .stderr_only("od: invalid character 'H' in type string ‘fH’\n");
}

#[test]
fn test_fb() {
    // gvnix: GNU 9.4 has no bfloat16 type and rejects `-tfB`:
    // `od: invalid character 'B' in type string 'fB'`, exit 1 (measured byte for
    // byte with `cargo xtask gnu-run od -- -tfB`). uutils converts `-tfB`; the
    // reference wins, so the port asserts GNU's rejection instead. The error is
    // reported before any input is read, so no stdin is piped (upstream's input
    // fed the conversion that never happens).
    new_ucmd!()
        .arg("--endian=little")
        .arg("-tfB")
        .arg("-w8")
        .fails_with_code(1)
        .stderr_only("od: invalid character 'B' in type string ‘fB’\n");
}

#[test]
fn test_f32() {
    let input: [u8; 28] = [
        0x52, 0x06, 0x9e, 0xbf, // 0xbf9e0652 -1.2345679
        0x4e, 0x61, 0x3c, 0x4b, // 0x4b3c614e 12345678
        0x0f, 0x9b, 0x94, 0xfe, // 0xfe949b0f -9.876543E37
        0x00, 0x00, 0x00, 0x80, // 0x80000000 -0.0
        0xff, 0xff, 0xff, 0x7f, // 0x7fffffff NaN
        0xc2, 0x16, 0x01, 0x00, // 0x000116c2 1e-40
        0x00, 0x00, 0x7f, 0x80,
    ]; // 0x807f0000 -1.1663108E-38
    // gvnix: GNU 9.4 prints the NaN in lower case (`nan`), not uutils' `NaN` — measured
    // with `/usr/bin/od (GNU coreutils) 9.4 --endian=little -f` on this exact input. The
    // rest of the line is byte-identical, so the port keeps GNU's spelling.
    let expected_output = unindent(
        "
            0000000      -1.2345679        12345678   -9.876543e+37              -0
            0000020             nan           1e-40  -1.1663108e-38
            0000034
            ",
    );
    new_ucmd!()
        .arg("--endian=little")
        .arg("-f")
        .run_piped_stdin(&input[..])
        .success()
        .stdout_only(expected_output);
}

#[test]
fn test_f64() {
    let input: [u8; 40] = [
        0x27, 0x6b, 0x0a, 0x2f, 0x2a, 0xee, 0x45,
        0x43, // 0x4345EE2A2F0A6B27 12345678912345678
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // 0x0000000000000000 0
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10,
        0x80, // 0x8010000000000000 -2.2250738585072014e-308
        0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, // 0x0000000000000001 5e-324 (subnormal)
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xc0,
    ]; // 0xc000000000000000 -2
    let expected_output = unindent(
        "
            0000000        12345678912345678                        0
            0000020 -2.2250738585072014e-308                   5e-324
            0000040                       -2
            0000050
            ",
    );
    new_ucmd!()
        .arg("--endian=little")
        .arg("-F")
        .run_piped_stdin(&input[..])
        .success()
        .stdout_only(expected_output);
}

#[test]
fn test_multibyte() {
    let input = "’‐ˆ‘˜語🙂✅🐶𝛑Universität Tübingen \u{1B000}"; // spell-checker:disable-line
    new_ucmd!()
        .args(&["-t", "c"])
        .run_piped_stdin(input.as_bytes())
        .success()
        .stdout_only(unindent(
            r"
            0000000 342 200 231 342 200 220 313 206 342 200 230 313 234 350 252 236
            0000020 360 237 231 202 342 234 205 360 237 220 266 360 235 233 221   U
            0000040   n   i   v   e   r   s   i   t 303 244   t       T 303 274   b
            0000060   i   n   g   e   n     360 233 200 200
            0000072
            ",
        ));
}

#[test]
fn test_width() {
    let input: [u8; 8] = [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
    let expected_output = unindent(
        "
            0000000 000000 000000
            0000004 000000 000000
            0000010
            ",
    );

    new_ucmd!()
        .arg("-w4")
        .arg("-v")
        .run_piped_stdin(&input[..])
        .success()
        .stdout_only(expected_output);
}

#[test]
fn test_invalid_width() {
    let input: [u8; 4] = [0x00, 0x00, 0x00, 0x00];
    let expected_output = unindent(
        "
            0000000 000000
            0000002 000000
            0000004
            ",
    );

    new_ucmd!()
        .arg("-w5")
        .arg("-v")
        .run_piped_stdin(&input[..])
        .success()
        .stderr_is_bytes("od: warning: invalid width 5; using 2 instead\n".as_bytes())
        .stdout_is(expected_output);
}

#[test]
fn test_zero_width() {
    // gvnix: GNU 9.4 aborts on `-w0` — silent exit 134, measured with
    // `cargo xtask gnu-run od -- -w0 -An`; the golden suite pins the rejection as
    // `od-width-zero-rejected`. Upstream expects uutils' own error message and
    // exit 1, which is not GNU behaviour either; review round 1, item 6 decided
    // gvnix rejects every width ≤ 0 with the usual wording instead of reproducing
    // the crash (05 §G9 reads every exit in 129..=192 as a signal death).
    new_ucmd!()
        .arg("-w0")
        .arg("-An")
        .fails_with_code(1)
        .stderr_is("od: invalid -w argument '0'\n")
        .stdout_is_bytes(b"");
}

#[test]
fn test_negative_width_argument() {
    // gvnix: GNU 9.4 aborts on `-w-1` (silent exit 134, measured with
    // `cargo xtask gnu-run od -- -w-1 -An`), but 05 §G9 reads every exit in
    // 129..=192 as a signal death and its edge-huge cases feed
    // `--width=-9223372036854775808` to every applet. gvnix rejects a negative
    // width with the usual invalid-argument wording instead (docs/05 §G9: "rejecting
    // the value ... fine"); see NOTES.md and the golden `od-width-negative`.
    // `-w0` gets the same treatment (`test_zero_width`).
    new_ucmd!()
        .arg("-w-1")
        .arg("-An")
        .fails_with_code(1)
        .stderr_only("od: invalid -w argument '-1'\n");
}

#[test]
fn test_non_numeric_width_argument() {
    new_ucmd!()
        .arg("-ww")
        .arg("-An")
        .fails_with_code(1)
        .stderr_only("od: invalid -w argument 'w'\n");
}

#[test]
fn test_width_without_value() {
    let input: [u8; 40] = [0; 40];
    let expected_output = unindent("
            0000000 000000 000000 000000 000000 000000 000000 000000 000000 000000 000000 000000 000000 000000 000000 000000 000000
            0000040 000000 000000 000000 000000
            0000050
            ");

    new_ucmd!()
        .arg("-w")
        .run_piped_stdin(&input[..])
        .success()
        .stdout_only(expected_output);
}

#[test]
fn test_very_wide_ascii_output() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.write("data-a", "x");
    ucmd.arg("-a")
        .arg("-w65537")
        .arg("-An")
        .arg("data-a")
        .succeeds()
        .stdout_only("   x\n");
}

#[test]
fn test_very_wide_char_output() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.write("data-c", "x");
    ucmd.arg("-c")
        .arg("-w65537")
        .arg("-An")
        .arg("data-c")
        .succeeds()
        .stdout_only("   x\n");
}

#[test]
fn test_very_wide_hex_byte_output() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.write_bytes("data-x", &[0x42]);
    ucmd.arg("-tx1")
        .arg("-w65537")
        .arg("-An")
        .arg("data-x")
        .succeeds()
        .stdout_only(" 42\n");
}

#[test]
fn test_very_wide_hex_byte_ascii_dump() {
    const WIDTH: usize = 100_000;
    let expected = format!(" 41{}  >A<\n", " ".repeat(WIDTH * 3 - 3));

    new_ucmd!()
        .arg("-An")
        .arg(format!("-w{WIDTH}"))
        .arg("-tx1z")
        .ignore_stdin_write_error()
        .pipe_in("A")
        .succeeds()
        .stdout_only(expected);
}

#[test]
fn test_suppress_duplicates() {
    let input: [u8; 41] = [
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ];
    let expected_output = unindent(
        "
            0000000 00000000000
                     0000  0000
            *
            0000020 00000000001
                     0001  0000
            0000024 00000000000
                     0000  0000
            *
            0000050 00000000000
                     0000
            0000051
            ",
    );

    new_ucmd!()
        .arg("-w4")
        .arg("-O")
        .arg("-x")
        .run_piped_stdin(&input[..])
        .success()
        .stdout_only(expected_output);
}

#[test]
fn test_big_endian() {
    let input: [u8; 8] = [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]; // 0xc000000000000000 -2

    let expected_output = unindent(
        "
        0000000                              -2
                             -2               0
                       c0000000        00000000
                   c000    0000    0000    0000
        0000010
        ",
    );

    new_ucmd!()
        .arg("--endian=big")
        .arg("-F")
        .arg("-f")
        .arg("-X")
        .arg("-x")
        .run_piped_stdin(&input[..])
        .success()
        .stdout_only(&expected_output);
    new_ucmd!()
        .arg("--endian=b")
        .arg("-F")
        .arg("-f")
        .arg("-X")
        .arg("-x")
        .run_piped_stdin(&input[..])
        .success()
        .stdout_only(expected_output);
}

#[test]
#[allow(non_snake_case)]
fn test_alignment_Xxa() {
    let input: [u8; 8] = [0x0A, 0x0D, 0x65, 0x66, 0x67, 0x00, 0x9e, 0x9f];

    let expected_output = unindent(
        "
        0000000        66650d0a        9f9e0067
                   0d0a    6665    0067    9f9e
                 nl  cr   e   f   g nul  rs  us
        0000010
        ",
    );

    // in this case the width of the -a (8-bit) determines the alignment for the other fields
    new_ucmd!()
        .arg("--endian=little")
        .arg("-X")
        .arg("-x")
        .arg("-a")
        .run_piped_stdin(&input[..])
        .success()
        .stdout_only(expected_output);
}

#[test]
#[allow(non_snake_case)]
fn test_alignment_Fx() {
    let input: [u8; 8] = [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC0]; // 0xc000000000000000 -2

    let expected_output = unindent(
        "
        0000000                       -2
                  0000  0000  0000  c000
        0000010
        ",
    );

    // in this case the width of the -F (64-bit) determines the alignment for the other field
    new_ucmd!()
        .arg("--endian=little")
        .arg("-F")
        .arg("-x")
        .run_piped_stdin(&input[..])
        .success()
        .stdout_only(expected_output);
}

#[test]
fn test_max_uint() {
    let input = [0xFFu8; 8];
    let expected_output = unindent(
        "
            0000000          1777777777777777777777
                        37777777777     37777777777
                     177777  177777  177777  177777
                    377 377 377 377 377 377 377 377
                               18446744073709551615
                         4294967295      4294967295
                      65535   65535   65535   65535
                    255 255 255 255 255 255 255 255
            0000010
            ",
    );

    new_ucmd!()
        .arg("--format=o8")
        .arg("-Oobtu8") // spell-checker:disable-line
        .arg("-Dd")
        .arg("--format=u1")
        .run_piped_stdin(&input[..])
        .success()
        .stdout_only(expected_output);
}

#[test]
fn test_hex_offset() {
    let input = [0u8; 0x1F];
    let expected_output = unindent(
        "
            000000 00000000 00000000 00000000 00000000
                   00000000 00000000 00000000 00000000
            000010 00000000 00000000 00000000 00000000
                   00000000 00000000 00000000 00000000
            00001f
            ",
    );

    new_ucmd!()
        .arg("-Ax")
        .arg("-X")
        .arg("-X")
        .run_piped_stdin(&input[..])
        .success()
        .stdout_only(expected_output);
}

#[test]
fn test_dec_offset() {
    let input = [0u8; 19];
    let expected_output = unindent(
        "
            0000000 00000000 00000000 00000000 00000000
                    00000000 00000000 00000000 00000000
            0000016 00000000
                    00000000
            0000019
            ",
    );

    new_ucmd!()
        .arg("-Ad")
        .arg("-X")
        .arg("-X")
        .run_piped_stdin(&input[..])
        .success()
        .stdout_only(expected_output);
}

#[test]
fn test_no_offset() {
    const LINE: &str = " 00000000 00000000 00000000 00000000\n";
    let input = [0u8; 31];
    let expected_output = [LINE, LINE, LINE, LINE].join("");

    new_ucmd!()
        .arg("-An")
        .arg("-X")
        .arg("-X")
        .run_piped_stdin(&input[..])
        .success()
        .stdout_only(expected_output);
}

#[test]
fn test_invalid_offset() {
    new_ucmd!().arg("-Ab").fails();
}

#[test]
fn test_invalid_traditional_offsets_are_filenames() {
    // gvnix: GNU 9.4's traditional offset grammar is wider than uutils': `++0` and
    // `+ 0` parse as offset 0 (measured with `cargo xtask gnu-run od -- ++0` and
    // `cargo xtask gnu-run od -- '+ 0'`: both dump `0000000`, exit 0), so only `+-0`
    // and `-0` are file names. The reference wins; od follows GNU.
    new_ucmd!()
        .arg("+-0")
        .fails_with_code(1)
        .stderr_only("od: +-0: No such file or directory\n");

    new_ucmd!()
        .arg("--")
        .arg("-0")
        .fails_with_code(1)
        .stderr_only("od: -0: No such file or directory\n");

    for input in ["++0", "+ 0"] {
        new_ucmd!()
            .arg(input)
            .ignore_stdin_write_error()
            .pipe_in("")
            .succeeds()
            .stdout_only("0000000\n");
    }
}

// gvnix: `test_traditional_offset_overflow_diagnosed` is NOT ported: it expects
// uutils' ERANGE diagnostic ("Result too large") for a 255-digit traditional
// offset, but GNU 9.4 treats the overflowing operand as a filename
// (`od: 777…7: No such file or directory`, measured with
// `cargo xtask gnu-run od -- - 777…7`). od follows GNU, so there is no ERANGE
// path to port. See UPSTREAM.md.

#[test]
fn test_empty_offset() {
    // gvnix: GNU 9.4 rejects an empty `-A` value with the `%c` message, printing
    // a NUL byte for the missing character — measured byte for byte with
    // `cargo xtask gnu-run od -- -A ""`. Upstream expects uutils' own wording
    // ("Radix cannot be empty, …"), which GNU never prints.
    new_ucmd!().arg("-A").arg("").fails().stderr_only(
        "od: invalid output address radix '\0'; it must be one character from [doxn]\n",
    );
}

#[test]
fn test_offset_compatibility() {
    let input = [0u8; 4];
    let expected_output = " 000000 000000\n";

    new_ucmd!()
        .arg("-Anone")
        .ignore_stdin_write_error()
        .pipe_in(input)
        .succeeds()
        .stdout_only(expected_output);
}

#[test]
fn test_skip_bytes() {
    let input = "abcdefghijklmnopq";
    new_ucmd!()
        .arg("-c")
        .arg("--skip-bytes=5")
        .run_piped_stdin(input.as_bytes())
        .success()
        .stdout_only(unindent(
            "
            0000005   f   g   h   i   j   k   l   m   n   o   p   q
            0000021
            ",
        ));
}

#[test]
fn test_skip_bytes_hex() {
    let input = "abcdefghijklmnopq";
    new_ucmd!()
        .arg("-c")
        .arg("--skip-bytes=0xB")
        .run_piped_stdin(input.as_bytes())
        .success()
        .stdout_only(unindent(
            "
            0000013   l   m   n   o   p   q
            0000021
            ",
        ));
    new_ucmd!()
        .arg("-c")
        .arg("--skip-bytes=0xE")
        .run_piped_stdin(input.as_bytes())
        .success()
        .stdout_only(unindent(
            "
            0000016   o   p   q
            0000021
            ",
        ));
}

#[test]
fn test_skip_bytes_consumes_single_input() {
    run_skip_across_inputs(&[("g", "a")], 1, "");
}

#[test]
fn test_skip_bytes_consumes_two_inputs() {
    run_skip_across_inputs(&[("g", "a"), ("h", "b")], 2, "");
}

#[test]
fn test_skip_bytes_consumes_three_inputs() {
    run_skip_across_inputs(&[("g", "a"), ("h", "b"), ("i", "c")], 3, "");
}

#[test]
fn test_skip_bytes_prints_after_consuming_multiple_inputs() {
    run_skip_across_inputs(
        &[("g", "a"), ("h", "b"), ("i", "c"), ("j", "d")],
        3,
        "   d\n",
    );
}

#[cfg(target_os = "linux")]
#[test]
fn test_skip_bytes_proc_file_without_seeking() {
    let proc_path = Path::new("/proc/version");
    if !proc_path.exists() {
        return;
    }

    let Ok(contents) = std::fs::read(proc_path) else {
        return;
    };

    if contents.is_empty() {
        return;
    }

    let (at, mut ucmd) = at_and_ucmd!();
    at.write("after", "e");

    ucmd.arg("-An")
        .arg("-c")
        .arg("-j")
        .arg(contents.len().to_string())
        .arg(proc_path)
        .arg("after")
        .succeeds()
        .stdout_only("   e\n");
}

#[test]
fn test_skip_bytes_error() {
    let input = "12345";
    new_ucmd!()
        .arg("--skip-bytes=10")
        .run_piped_stdin(input.as_bytes())
        .failure();
}

// The skip is measured over all the inputs joined together, and the message
// says so, matching GNU od.
#[test]
fn test_skip_bytes_past_end_message() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.write("a", "abc");
    at.write("b", "de");
    ucmd.arg("-j6")
        .arg("a")
        .arg("b")
        .fails_with_code(1)
        .no_stdout()
        .stderr_only("od: cannot skip past end of combined input\n");
}

// A seekable special file such as /dev/null can be skipped past its (empty)
// end without error, matching GNU od.
#[cfg(unix)]
#[test]
fn test_skip_bytes_past_end_of_seekable_device() {
    new_ucmd!()
        .arg("-j1")
        .arg("/dev/null")
        .succeeds()
        .stdout_only("0000001\n");
}

// Skipping past the end of a regular file is an error and must not print a
// trailing offset line, matching GNU od.
#[test]
fn test_skip_bytes_past_end_no_offset() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.write("f", "hello");
    ucmd.arg("-j10").arg("f").fails().no_stdout();
}

#[test]
fn test_read_bytes() {
    let scene = TestScenario::new(util_name!());
    let fixtures = &scene.fixtures;

    let input = "abcdefghijklmnopqrstuvwxyz\n12345678";

    fixtures.write("f1", input);
    let file = fixtures.open("f1");
    #[cfg(unix)]
    let mut file_shadow = file.try_clone().unwrap();

    scene
        .ucmd()
        .arg("--endian=little")
        .arg("--read-bytes=27")
        .set_stdin(file)
        .succeeds()
        .stdout_only(unindent(ALPHA_OUT));

    // On unix platforms, confirm that only 27 bytes and strictly no more were read from stdin.
    // Leaving stdin in the correct state is required for GNU compatibility.
    #[cfg(unix)]
    {
        // skip(27) to skip the 27 bytes that should have been consumed with the
        // --read-bytes flag.
        let expected_bytes_remaining_in_stdin: Vec<_> = input.bytes().skip(27).collect();
        let mut bytes_remaining_in_stdin = vec![];
        assert_eq!(
            file_shadow
                .read_to_end(&mut bytes_remaining_in_stdin)
                .unwrap(),
            expected_bytes_remaining_in_stdin.len()
        );
        assert_eq!(expected_bytes_remaining_in_stdin, bytes_remaining_in_stdin);
    }
}

#[test]
fn test_ascii_dump() {
    let input: [u8; 22] = [
        0x00, 0x01, 0x0a, 0x0d, 0x10, 0x1f, 0x20, 0x61, 0x62, 0x63, 0x7d, 0x7e, 0x7f, 0x80, 0x90,
        0xa0, 0xb0, 0xc0, 0xd0, 0xe0, 0xf0, 0xff,
    ];
    new_ucmd!()
        .arg("-tx1zacz")    // spell-checker:disable-line
        .run_piped_stdin(&input[..])
        .success()
        .stdout_only(unindent(
            r"
            0000000  00  01  0a  0d  10  1f  20  61  62  63  7d  7e  7f  80  90  a0  >...... abc}~....<
                    nul soh  nl  cr dle  us  sp   a   b   c   }   ~ del nul dle  sp
                     \0 001  \n  \r 020 037       a   b   c   }   ~ 177 200 220 240  >...... abc}~....<
            0000020  b0  c0  d0  e0  f0  ff                                          >......<
                      0   @   P   `   p del
                    260 300 320 340 360 377                                          >......<
            0000026
            ",
        ));
}

#[test]
fn test_filename_parsing() {
    // files "a" and "x" both exists, but are no filenames in the command line below
    // "-f" must be treated as a filename, it contains the text: minus lowercase f
    // so "-f" should not be interpreted as a formatting option.
    // gvnix: the fixture file "-f" (content "minus lowercase f\n") ships in
    // tests/fixtures/od/, copied verbatim from upstream's tests/fixtures/od/.
    new_ucmd!()
        .arg("--format")
        .arg("a")
        .arg("-A")
        .arg("x")
        .arg("--")
        .arg("-f")
        .succeeds()
        .stdout_only(unindent(
            "
            000000   m   i   n   u   s  sp   l   o   w   e   r   c   a   s   e  sp
            000010   f  nl
            000012
            ",
        ));
}

#[test]
fn test_stdin_offset() {
    let input = "abcdefghijklmnopq";
    new_ucmd!()
        .arg("-c")
        .arg("+5")
        .run_piped_stdin(input.as_bytes())
        .success()
        .stdout_only(unindent(
            "
            0000005   f   g   h   i   j   k   l   m   n   o   p   q
            0000021
            ",
        ));
}

#[test]
fn test_traditional_decimal_dot_offset() {
    // gvnix: GNU 9.4 does not accept a decimal point in a traditional offset: `+1.`
    // is a file name, so the run dies with `od: +1.: No such file or directory`,
    // exit 1 (measured with `cargo xtask gnu-run od -- +1.`). uutils parses `+1.` as
    // offset 1 and dumps from there; the reference wins, so the port asserts GNU's
    // rejection instead. The file operand fails to open before stdin is read, so
    // no stdin is piped.
    new_ucmd!()
        .arg("+1.")
        .fails_with_code(1)
        .stderr_only("od: +1.: No such file or directory\n");
}

#[test]
fn test_traditional_dot_block_offset() {
    // gvnix: GNU 9.4 does not accept the `b` size suffix in a traditional offset
    // either: `+1.b` is a file name (`od: +1.b: No such file or directory`, exit 1;
    // measured with `cargo xtask gnu-run od -- +1.b`). uutils parses it as offset
    // 512 and dumps from there; the reference wins, so the port asserts GNU's
    // rejection instead. The file operand fails to open before stdin is read, so
    // no stdin is piped.
    new_ucmd!()
        .arg("+1.b")
        .fails_with_code(1)
        .stderr_only("od: +1.b: No such file or directory\n");
}

#[test]
fn test_file_offset() {
    // gvnix: operands "-f" (the fixture file, content "minus lowercase f\n") and
    // "10" (a traditional octal offset: skip 8 bytes), matching GNU od's
    // `[FILE]… [POS]` operand grammar.
    new_ucmd!()
        .arg("-c")
        .arg("--")
        .arg("-f")
        .arg("10")
        .succeeds()
        .stdout_only(unindent(
            r"
            0000010   w   e   r   c   a   s   e       f  \n
            0000022
            ",
        ));
}

#[test]
fn test_traditional() {
    // note gnu od does not align both lines
    // gvnix: that note is the deviation: GNU 9.4 prints the `-a` line with a fixed
    // 10-space indent, not aligned under the `-c` data column (the ported expected
    // output was uutils' aligned form). Measured byte for byte with
    // `cargo xtask gnu-run od -- --traditional -a -c - 10 0`; the port's output is
    // identical to it.
    let input = "abcdefghijklmnopq";
    new_ucmd!()
        .arg("--traditional")
        .arg("-a")
        .arg("-c")
        .arg("-")
        .arg("10")
        .arg("0")
        .run_piped_stdin(input.as_bytes())
        .success()
        .stdout_only(unindent(
            r"
            0000010 (0000000)   i   j   k   l   m   n   o   p   q
                      i   j   k   l   m   n   o   p   q
            0000021 (0000011)
            ",
        ));
}

#[test]
fn test_traditional_with_skip_bytes_override() {
    // --skip-bytes is ignored in this case
    let input = "abcdefghijklmnop";
    new_ucmd!()
        .arg("--traditional")
        .arg("--skip-bytes=10")
        .arg("-c")
        .arg("0")
        .run_piped_stdin(input.as_bytes())
        .success()
        .stdout_only(unindent(
            r"
            0000000   a   b   c   d   e   f   g   h   i   j   k   l   m   n   o   p
            0000020
            ",
        ));
}

#[test]
fn test_traditional_with_skip_bytes_non_override() {
    // no offset specified in the traditional way, so --skip-bytes is used
    let input = "abcdefghijklmnop";
    new_ucmd!()
        .arg("--traditional")
        .arg("--skip-bytes=10")
        .arg("-c")
        .run_piped_stdin(input.as_bytes())
        .success()
        .stdout_only(unindent(
            r"
            0000012   k   l   m   n   o   p
            0000020
            ",
        ));
}

#[test]
fn test_traditional_error() {
    // file "0" exists - don't fail on that, but --traditional only accepts a single input
    new_ucmd!()
        .arg("--traditional")
        .arg("0")
        .arg("0")
        .arg("0")
        .arg("0")
        .fails();
}

#[test]
fn test_traditional_only_label() {
    // gvnix: uutils' expected offsets and alignment are wrong against the reference:
    // GNU 9.4 labels the first dump with the octal offset `10` (= 8) and prints the
    // `-a` lines with a fixed 10-space indent (measured byte for byte with
    // `cargo xtask gnu-run od -- -An --traditional -a -c - 10 0x10`; the port's
    // output is identical to it). uutils skipped 0x10 (= 16) and aligned both lines.
    let input = "abcdefghijklmnopqrstuvwxyz";
    new_ucmd!()
        .arg("-An")
        .arg("--traditional")
        .arg("-a")
        .arg("-c")
        .arg("-")
        .arg("10")
        .arg("0x10")
        .run_piped_stdin(input.as_bytes())
        .success()
        .stdout_only(unindent(
            r"
            (0000010)   i   j   k   l   m   n   o   p   q   r   s   t   u   v   w   x
                      i   j   k   l   m   n   o   p   q   r   s   t   u   v   w   x
            (0000030)   y   z
                      y   z
            (0000032)
            ",
        ));
}

#[test]
fn test_od_invalid_bytes() {
    const INVALID_SIZE: &str = "x";
    const INVALID_SUFFIX: &str = "1fb4t";
    const BIG_SIZE: &str = "1Y";

    // NOTE:
    // GNU's od (8.32) with option '--width' does not accept 'Y' as valid suffix.
    // According to the man page it should be valid in the same way it is valid for
    // '--read-bytes' and '--skip-bytes'.

    let options = [
        "--read-bytes",
        "--skip-bytes",
        "--width",
        // "--strings", // TODO: consider testing here once '--strings' is implemented
    ];
    for option in &options {
        new_ucmd!()
            .arg(format!("{option}={INVALID_SIZE}"))
            .arg("file")
            .fails_with_code(1)
            .stderr_only(format!("od: invalid {option} argument '{INVALID_SIZE}'\n"));

        new_ucmd!()
            .arg(format!("{option}={INVALID_SUFFIX}"))
            .arg("file")
            .fails_with_code(1)
            .stderr_only(format!(
                "od: invalid suffix in {option} argument '{INVALID_SUFFIX}'\n"
            ));

        // gvnix: GNU 9.4 does not accept `Y` as a `--width` suffix (the NOTE above
        // agrees) and reports `invalid suffix in --width argument '1Y'` — measured
        // with `cargo xtask gnu-run od -- --width=1Y /dev/null`. Upstream expects
        // `too large` here because uutils accepts `Y` for `--width`; od follows
        // GNU, so this one expectation differs for `--width`.
        let big = if *option == "--width" {
            format!("od: invalid suffix in {option} argument '{BIG_SIZE}'\n")
        } else {
            format!("od: {option} argument '{BIG_SIZE}' too large\n")
        };
        new_ucmd!()
            .arg(format!("{option}={BIG_SIZE}"))
            .arg("file")
            .fails_with_code(1)
            .stderr_only(big);
    }
}

#[test]
fn test_od_options_after_filename() {
    let file = "test";
    let (at, mut ucmd) = at_and_ucmd!();
    let input: [u8; 4] = [0x68, 0x1c, 0xbb, 0xfd];
    at.write_bytes(file, &input);

    ucmd.arg(file)
        .arg("-v")
        .arg("-An")
        .arg("-t")
        .arg("x2")
        .succeeds()
        .stdout_only(" 1c68 fdbb\n");
}

#[test]
fn test_od_strings_option() {
    // Test -S option: output strings of at least N graphic chars
    //
    // gvnix: every invocation below pipes stdin and may finish before the harness's
    // writer thread gets scheduled (`-N` limits can leave stdin unread), so the write
    // can fail with EPIPE. That is the harness racing the child's exit, not an od
    // behaviour, so `ignore_stdin_write_error` keeps it from failing the test (the
    // same pattern as `head`/`cut`; the stdout/exit assertions still verify od).

    // Test -S0: output all null-terminated strings regardless of length
    new_ucmd!()
        .arg("-S0")
        .ignore_stdin_write_error()
        .pipe_in(b"hello\x00world\x00")
        .succeeds()
        .stdout_is("0000000 hello\n0000006 world\n");

    // Test -S0 with single character strings
    new_ucmd!()
        .arg("-S0")
        .ignore_stdin_write_error()
        .pipe_in(b"a\x00b\x00cd\x00")
        .succeeds()
        .stdout_is("0000000 a\n0000002 b\n0000004 cd\n");

    // Test with null-terminated strings
    new_ucmd!()
        .arg("-S3")
        .ignore_stdin_write_error()
        .pipe_in(b"\x01hello\x00world\x00ab\x00")
        .succeeds()
        .stdout_is("0000001 hello\n0000007 world\n");

    // Test with -S10 to show only strings with minimum length
    new_ucmd!()
        .arg("-S10")
        .ignore_stdin_write_error()
        .pipe_in(b"\x01          \x00          \x00")
        .succeeds()
        .stdout_is("0000001           \n0000014           \n");

    // Test with unterminated string at EOF (should not output)
    new_ucmd!()
        .arg("-S10")
        .ignore_stdin_write_error()
        .pipe_in(b"          ")
        .succeeds()
        .no_output();

    // Test with -N limit and pending string (should output even without null).
    // gvnix: GNU 9.4 computes the start as `address - len - 1`, which underflows when
    // `-N` cuts the string mid-run; the wrapped `u64::MAX` prints as octal
    // `1777777777777777777777` — measured with `/usr/bin/od -N2 -S1` on "  ". uutils
    // prints `0000000`; the port keeps GNU's bytes.
    let expected = "1777777777777777777777   \n";
    new_ucmd!()
        .arg("-N2")
        .arg("-S1")
        .ignore_stdin_write_error()
        .pipe_in("  ")
        .succeeds()
        .stdout_is(expected);

    // Test with -N limit and string too short
    new_ucmd!()
        .arg("-N11")
        .arg("-S11")
        .ignore_stdin_write_error()
        .pipe_in(b"          \x00")
        .succeeds()
        .no_output();

    // Test with no address prefix (-An)
    new_ucmd!()
        .arg("-S3")
        .arg("-An")
        .ignore_stdin_write_error()
        .pipe_in(b"hello\x00world\x00")
        .succeeds()
        .stdout_is("hello\nworld\n");
}

#[test]
fn test_od_eintr_handling() {
    // gvnix: od has no PartialReader, so there is no EINTR retry logic of its
    // own to verify; the body is a plain file-read regression test (GNU
    // compatible), kept verbatim. Upstream's comments about PartialReader do
    // not apply here.
    // Test that od properly handles EINTR (ErrorKind::Interrupted) during read operations
    // This verifies the signal interruption retry logic in PartialReader implementation

    let file = "test_eintr";
    let (at, mut ucmd) = at_and_ucmd!();

    // Create test data
    let test_data = [0x48, 0x65, 0x6c, 0x6c, 0x6f, 0x0a]; // "Hello\n"
    at.write_bytes(file, &test_data);

    // Test that od can handle interrupted reads during file processing
    // The EINTR handling in PartialReader should retry and complete successfully
    ucmd.arg(file)
        .arg("-t")
        .arg("c")
        .succeeds()
        .no_stderr()
        .stdout_contains("H"); // Should contain 'H' from "Hello"

    // Test with skip and offset options to exercise different code paths
    // Create a new command instance to avoid "already run this UCommand" error
    let (at, mut ucmd2) = at_and_ucmd!();
    at.write_bytes(file, &test_data);

    ucmd2
        .arg(file)
        .arg("-j")
        .arg("1")
        .arg("-N")
        .arg("3")
        .arg("-t")
        .arg("c")
        .succeeds()
        .no_stderr()
        .stdout_contains("e"); // Should contain 'e' from "ello"
}

// Regression test: od should handle write errors to /dev/full without aborting.
#[test]
#[cfg(target_os = "linux")]
fn test_write_error_dev_full() {
    use std::fs::File;

    let dev_full = File::create("/dev/full").expect("Failed to open /dev/full");

    new_ucmd!()
        .arg("-An")
        .ignore_stdin_write_error()
        .pipe_in("abcd")
        .set_stdout(dev_full)
        .fails()
        .code_is(1)
        .stderr_contains("No space left on device");
}

#[test]
fn test_hex_lowercase() {
    let input = [0u8; 10];
    // Test verifies that the output hex byte offset is in lowercase
    new_ucmd!()
        .arg("-Ax")
        .run_piped_stdin(input)
        .success()
        .no_stderr()
        .stdout_only(unindent(
            r"
                000000 000000 000000 000000 000000 000000
                00000a
            ",
        ));
}

#[test]
#[cfg(not(windows))]
fn test_is_a_directory() {
    let scene = TestScenario::new(util_name!());
    let fixtures = &scene.fixtures;

    fixtures.mkdir("a");

    scene
        .ucmd()
        .args(&["a"])
        .fails_with_code(1)
        .stderr_is("od: a: Is a directory\n");
}

// Regression: offset must be 4, not 3, and -N must be respected
#[test]
fn test_od_strings_with_n_flag() {
    let input = b"foo\0bar\0";

    // gvnix: with `-N7` GNU's end check (`end - string_min <= address`) stops before
    // "bar" can start (7 - 3 = 4 <= 4), so only "foo" prints — measured with
    // `/usr/bin/od --strings -N7` on this input. uutils prints "bar" too; the port keeps
    // GNU's bytes. `-N8` (below) is the case where "bar" fits and prints at offset 4.
    new_ucmd!()
        .args(&["--strings", "-N7"])
        .run_piped_stdin(&input[..])
        .success()
        .stdout_only("0000000 foo\n");

    new_ucmd!()
        .args(&["--strings", "-N8"])
        .run_piped_stdin(&input[..])
        .success()
        .stdout_only("0000000 foo\n0000004 bar\n");
}

// gvnix: the upstream `mod diagnostics` (uutils' `feat_diagnostics` feature) is
// NOT ported: gvnix's od prints plain `od: …` messages only, never uutils'
// terminal snippets. Its fourth test, `test_plain_message_when_stderr_is_a_pipe`,
// is the plain-message case and IS ported below, verbatim.

#[test]
fn test_plain_message_when_stderr_is_a_pipe() {
    new_ucmd!()
        .args(&["-N", "3zz", "/dev/null"])
        .fails_with_code(1)
        .stderr_is("od: invalid suffix in -N argument '3zz'\n");
}

#[test]
fn test_hyphen_leading_byte_count_is_reported_as_invalid() {
    // GNU hands the argument after the option to that option even when it
    // starts with a hyphen, so it is reported as an invalid argument rather
    // than as an unknown option.
    for opt in ["-N", "-j"] {
        new_ucmd!()
            .args(&[opt, "-1"])
            .ignore_stdin_write_error()
            .pipe_in("")
            .fails()
            .stderr_contains(format!("invalid {opt} argument '-1'"));
    }
}
