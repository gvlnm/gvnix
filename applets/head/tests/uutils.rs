// upstream: tests/by-util/test_head.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2), same test names, copied as far as
//! possible verbatim with only the `uutests` imports changed to `gvnix_test`. The places
//! where the pinned upstream differs from GNU 9.4, or where gvnix reports something through
//! the core, are marked `// gvnix:` and listed in UPSTREAM.md. Excluded tests are listed
//! there too.

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

// spell-checker:ignore (words) bogusfile emptyfile abcdefghijklmnopqrstuvwxyz abcdefghijklmnopqrstu

use gvnix_test::new_ucmd;
use gvnix_test::util::TestScenario;
use gvnix_test::util_name;

static INPUT: &str = "lorem_ipsum.txt";

/// gvnix: the shim's `TestScenario::cmd` runs an external program, and there is no `seq`
/// beside the test binary. These fixtures are the same bytes `seq` produces, written
/// directly.
fn seq(from: u64, to: u64) -> String {
    (from..=to).map(|n| format!("{n}\n")).collect()
}

/// The same without the final newline (`head -c -1` of `seq 20000`).
fn seq_no_final_nl(from: u64, to: u64) -> String {
    let mut s = seq(from, to);
    s.pop();
    s
}

#[test]
fn test_invalid_arg() {
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}

#[test]
fn test_stdin_default() {
    new_ucmd!()
        .pipe_in_fixture(INPUT)
        .succeeds()
        .stdout_is_fixture("lorem_ipsum_default.expected");
}

#[test]
fn test_stdin_1_line_obsolete() {
    new_ucmd!()
        .args(&["-1"])
        .pipe_in_fixture(INPUT)
        .succeeds()
        .stdout_is_fixture("lorem_ipsum_1_line.expected");
}

#[test]
fn test_stdin_1_line() {
    new_ucmd!()
        .args(&["-n", "1"])
        .pipe_in_fixture(INPUT)
        .succeeds()
        .stdout_is_fixture("lorem_ipsum_1_line.expected");
}

#[test]
fn test_stdin_negative_23_line() {
    new_ucmd!()
        .args(&["-n", "-23"])
        .pipe_in_fixture(INPUT)
        .succeeds()
        .stdout_is_fixture("lorem_ipsum_1_line.expected");
}

#[test]
fn test_stdin_5_chars() {
    new_ucmd!()
        .args(&["-c", "5"])
        .pipe_in_fixture(INPUT)
        .succeeds()
        .stdout_is_fixture("lorem_ipsum_5_chars.expected");
}

#[test]
fn test_single_default() {
    new_ucmd!()
        .arg(INPUT)
        .succeeds()
        .stdout_is_fixture("lorem_ipsum_default.expected");
}

#[test]
fn test_single_1_line_obsolete() {
    new_ucmd!()
        .args(&["-1", INPUT])
        .succeeds()
        .stdout_is_fixture("lorem_ipsum_1_line.expected");
}

#[test]
fn test_single_1_line() {
    new_ucmd!()
        .args(&["-n", "1", INPUT])
        .succeeds()
        .stdout_is_fixture("lorem_ipsum_1_line.expected");
}

#[test]
fn test_single_1_line_presume_input_pipe() {
    new_ucmd!()
        .args(&["---presume-input-pipe", "-n", "1", INPUT])
        .succeeds()
        .stdout_is_fixture("lorem_ipsum_1_line.expected");
}

#[test]
fn test_single_5_chars() {
    new_ucmd!()
        .args(&["-c", "5", INPUT])
        .succeeds()
        .stdout_is_fixture("lorem_ipsum_5_chars.expected");
}

#[test]
fn test_verbose() {
    new_ucmd!()
        .args(&["-v", INPUT])
        .succeeds()
        .stdout_is_fixture("lorem_ipsum_verbose.expected");
}

#[test]
fn test_spams_newline() {
    new_ucmd!().pipe_in("a").succeeds().stdout_is("a");
}

#[test]
fn test_byte_syntax() {
    new_ucmd!()
        .args(&["-1c"])
        .pipe_in("abc")
        .succeeds()
        .stdout_is("a");
}

#[test]
fn test_line_syntax() {
    new_ucmd!()
        .args(&["-n", "2048m"])
        .pipe_in("a\n")
        .succeeds()
        .stdout_is("a\n");
}

#[test]
fn test_zero_terminated_syntax() {
    new_ucmd!()
        .args(&["-z", "-n", "1"])
        .pipe_in("x\0y")
        .succeeds()
        .stdout_is("x\0");
}

#[test]
fn test_zero_terminated_syntax_2() {
    new_ucmd!()
        .args(&["-z", "-n", "2"])
        .pipe_in("x\0y")
        .succeeds()
        .stdout_is("x\0y");
}

#[test]
fn test_non_terminated_input() {
    new_ucmd!()
        .args(&["-n", "-1"])
        .pipe_in("x\ny")
        .succeeds()
        .stdout_is("x\n");
}

#[test]
fn test_zero_terminated_negative_lines() {
    new_ucmd!()
        .args(&["-z", "-n", "-1"])
        .pipe_in("x\0y\0z\0")
        .succeeds()
        .stdout_is("x\0y\0");
}

#[test]
fn test_negative_byte_syntax() {
    new_ucmd!()
        .args(&["--bytes=-2"])
        .pipe_in("a\n")
        .succeeds()
        .no_output();
}

#[test]
fn test_negative_bytes_greater_than_input_size_stdin() {
    new_ucmd!()
        .args(&["-c", "-2"])
        .pipe_in("a")
        .succeeds()
        .no_output();
}

#[test]
fn test_negative_bytes_greater_than_input_size_file() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    at.write_bytes("f", b"a");
    ts.ucmd().args(&["-c", "-2", "f"]).succeeds().no_output();
}

#[test]
fn test_negative_zero_lines() {
    new_ucmd!()
        .arg("--lines=-0")
        .pipe_in("a\nb\n")
        .succeeds()
        .stdout_is("a\nb\n");
    new_ucmd!()
        .arg("--lines=-0")
        .pipe_in("a\nb")
        .succeeds()
        .stdout_is("a\nb");
}

#[test]
fn test_negative_zero_bytes() {
    new_ucmd!()
        .args(&["--bytes=-0"])
        .pipe_in("qwerty")
        .succeeds()
        .stdout_is("qwerty");
}

#[test]
fn test_zero_bytes_with_suffix() {
    // --bytes=0K makes head stop before draining stdin, so the harness's write may fail
    // with EPIPE. That is expected and must not fail the test.
    //
    // "0K" must be 0 bytes, not 1KiB (bare suffix parses as 1)
    new_ucmd!()
        .args(&["--bytes=0K"])
        .ignore_stdin_write_error()
        .pipe_in("qwerty")
        .ignore_stdin_write_error()
        .succeeds()
        .no_output();
    new_ucmd!()
        .args(&["--bytes=00K"])
        .ignore_stdin_write_error()
        .pipe_in("qwerty")
        .ignore_stdin_write_error()
        .succeeds()
        .no_output();
    new_ucmd!()
        .args(&["--bytes=+0K"])
        .ignore_stdin_write_error()
        .pipe_in("qwerty")
        .ignore_stdin_write_error()
        .succeeds()
        .no_output();
}

#[test]
fn test_no_such_file_or_directory() {
    new_ucmd!()
        .arg("no_such_file.toml")
        .fails()
        .stderr_contains("cannot open 'no_such_file.toml' for reading: No such file or directory");
}

#[test]
fn test_lines_leading_zeros() {
    new_ucmd!()
        .arg("--lines=010")
        .pipe_in("\n\n\n\n\n\n\n\n\n\n\n\n")
        .succeeds()
        .stdout_is("\n\n\n\n\n\n\n\n\n\n");
}

/// Test that each non-existent files gets its own error message printed.
#[test]
fn test_multiple_nonexistent_files() {
    new_ucmd!()
        .args(&["bogusfile1", "bogusfile2"])
        .fails()
        .stdout_does_not_contain("==> bogusfile1 <==")
        .stderr_contains("cannot open 'bogusfile1' for reading: No such file or directory")
        .stdout_does_not_contain("==> bogusfile2 <==")
        .stderr_contains("cannot open 'bogusfile2' for reading: No such file or directory");
}

// there was a bug not caught by previous tests
// where for negative n > 3, the total amount of lines
// was correct, but it would eat from the second line
#[test]
fn test_sequence_fixture() {
    new_ucmd!()
        .args(&["-n", "-10", "sequence"])
        .succeeds()
        .stdout_is_fixture("sequence.expected");
}

#[test]
fn test_file_backwards() {
    new_ucmd!()
        .args(&["-c", "-10", "lorem_ipsum.txt"])
        .succeeds()
        .stdout_is_fixture("lorem_ipsum_backwards_file.expected");
}

#[test]
fn test_zero_terminated() {
    new_ucmd!()
        .args(&["-z", "zero_terminated.txt"])
        .succeeds()
        .stdout_is_fixture("zero_terminated.expected");
}

#[test]
fn test_obsolete_extras() {
    new_ucmd!()
        .args(&["-5zv"])
        .pipe_in("1\x002\x003\x004\x005\x006")
        .succeeds()
        .stdout_is("==> standard input <==\n1\x002\x003\x004\x005\0");
}

#[test]
fn test_multiple_files() {
    new_ucmd!()
        .args(&["emptyfile.txt", "emptyfile.txt"])
        .succeeds()
        .stdout_is("==> emptyfile.txt <==\n\n==> emptyfile.txt <==\n");
}

#[test]
fn test_multiple_files_with_stdin() {
    new_ucmd!()
        .args(&["emptyfile.txt", "-", "emptyfile.txt"])
        .pipe_in("hello\n")
        .succeeds()
        .stdout_is(
            "==> emptyfile.txt <==

==> standard input <==
hello

==> emptyfile.txt <==
",
        );
}

#[test]
fn test_bad_utf8() {
    let bytes: &[u8] = b"\xfc\x80\x80\x80\x80\xaf";
    new_ucmd!()
        .args(&["-c", "6"])
        .pipe_in(bytes)
        .succeeds()
        .stdout_is_bytes(bytes);
}

#[test]
fn test_bad_utf8_lines() {
    let input: &[u8] =
        b"\xfc\x80\x80\x80\x80\xaf\nb\xfc\x80\x80\x80\x80\xaf\nb\xfc\x80\x80\x80\x80\xaf";
    let output = b"\xfc\x80\x80\x80\x80\xaf\nb\xfc\x80\x80\x80\x80\xaf\n";
    new_ucmd!()
        .args(&["-n", "2"])
        .pipe_in(input)
        .succeeds()
        .stdout_is_bytes(output);
}

#[test]
fn test_head_invalid_num() {
    // gvnix: a count above `uintmax_t` is refused in GNU's words (the pinned upstream
    // saturates it and succeeds), and GNU quotes the argument with ‘…’ (08 §1.1).
    for opt in ["1024R", "1Y"] {
        for (flag, kind) in [("-c", "bytes"), ("-n", "lines")] {
            new_ucmd!()
                .args(&[flag, opt, "emptyfile.txt"])
                .fails_with_code(1)
                .stderr_is(format!(
                    "head: invalid number of {kind}: ‘{opt}’: Value too large for defined data type\n"
                ));
        }
    }
    #[cfg(target_pointer_width = "32")]
    {
        let sizes = ["1000G", "10T"];
        for size in &sizes {
            new_ucmd!().args(&["-c", size]).succeeds();
        }
    }
    #[cfg(target_pointer_width = "32")]
    {
        let sizes = ["-1000G", "-10T"];
        for size in &sizes {
            new_ucmd!().args(&["-c", size]).succeeds().no_output();
        }
    }
    new_ucmd!()
        .args(&["-c", "-\u{b3}"])
        .fails_with_code(1)
        .stderr_is("head: invalid number of bytes: \u{2018}\u{b3}\u{2019}\n");
}

#[test]
fn test_head_num_with_undocumented_sign_bytes() {
    // tail: '-' is not documented (8.32 man pages)
    // head: '+' is not documented (8.32 man pages)
    const ALPHABET: &str = "abcdefghijklmnopqrstuvwxyz";
    new_ucmd!()
        .args(&["-c", "5"])
        .pipe_in(ALPHABET)
        .succeeds()
        .stdout_is("abcde");
    new_ucmd!()
        .args(&["-c", "-5"])
        .pipe_in(ALPHABET)
        .succeeds()
        .stdout_is("abcdefghijklmnopqrstu");
    new_ucmd!()
        .args(&["-c", "+5"])
        .pipe_in(ALPHABET)
        .succeeds()
        .stdout_is("abcde");
}

#[test]
fn test_presume_input_pipe_default() {
    new_ucmd!()
        .args(&["---presume-input-pipe"])
        .pipe_in_fixture(INPUT)
        .succeeds()
        .stdout_is_fixture("lorem_ipsum_default.expected");
}

#[test]
fn test_presume_input_pipe_5_chars() {
    new_ucmd!()
        .args(&["-c", "5", "---presume-input-pipe"])
        .pipe_in_fixture(INPUT)
        .succeeds()
        .stdout_is_fixture("lorem_ipsum_5_chars.expected");
}

#[test]
fn test_all_but_last_bytes_large_file_piped() {
    // Validate print-all-but-last-n-bytes with a large piped-in (i.e. non-seekable) file.
    let scene = TestScenario::new(util_name!());
    let fixtures = &scene.fixtures;

    // First, create all our fixtures (gvnix: `seq` output, written directly).
    let seq_20000_file_name = "seq_20000";
    let seq_19000_file_name = "seq_19000";
    let seq_19001_20000_file_name = "seq_19001_20000";
    fixtures.write(seq_20000_file_name, &seq(1, 20_000));
    fixtures.write(seq_19000_file_name, &seq(1, 19_000));
    let tail = seq(19_001, 20_000);
    fixtures.write(seq_19001_20000_file_name, &tail);

    let seq_19001_20000_file_length = tail.len();
    scene
        .ucmd()
        .args(&["-c", &format!("-{seq_19001_20000_file_length}")])
        .pipe_in_fixture(seq_20000_file_name)
        .succeeds()
        .stdout_only_fixture(seq_19000_file_name);
}

/// gvnix: not an upstream test. The all-but-last-bytes copy writes a chunk's non-held-back
/// prefix straight from the chunk instead of copying the whole chunk first
/// (`src/upstream/take.rs`), and that is only visible across chunk boundaries — so over an
/// input several times the stage's chunk size, to a pipe and to a file operand.
#[test]
fn test_all_but_last_bytes_beyond_one_chunk() {
    let body = seq(1, 200_000);
    let bytes = body.as_bytes();
    for back in [1usize, 7, 4096, 131072] {
        new_ucmd!()
            .args(&["-c", &format!("-{back}")])
            .pipe_in(bytes)
            .succeeds()
            .stdout_is_bytes(&bytes[..bytes.len() - back]);
    }
    let ts = TestScenario::new(util_name!());
    ts.fixtures.write("big.txt", &body);
    for back in [1usize, 4096] {
        ts.ucmd()
            .args(&["-c", &format!("-{back}")])
            .arg("big.txt")
            .succeeds()
            .stdout_is_bytes(&bytes[..bytes.len() - back]);
    }
}

#[test]
fn test_all_but_last_lines_large_file_presume_input_pipe() {
    // Validate print-all-but-last-n-lines on the non-seekable path for a large terminated
    // input. This input shape forces repeated buffer reuse while some chunks end mid-line.
    let scene = TestScenario::new(util_name!());
    let fixtures = &scene.fixtures;

    let input_file_name = "reused_line_chunks";
    let expected_output_file_name = "reused_line_chunks_elide_last";
    let line = "aaaaaa\n";
    let input_line_count: usize = 20_000;

    let mut input = String::with_capacity(line.len() * input_line_count);
    for _ in 0..input_line_count {
        input.push_str(line);
    }
    fixtures.write(input_file_name, &input);
    fixtures.write(
        expected_output_file_name,
        &line.repeat(input_line_count - 1),
    );

    scene
        .ucmd()
        .args(&["---presume-input-pipe", "-n", "-1", input_file_name])
        .succeeds()
        .stdout_only_fixture(expected_output_file_name);
}

#[test]
fn test_all_but_last_lines_large_file() {
    // Create our fixtures on the fly. We need the input file to be at least double
    // the size of BUF_SIZE as specified in head.rs. Go for something a bit bigger
    // than that.
    let scene = TestScenario::new(util_name!());
    let fixtures = &scene.fixtures;
    let seq_20000_file_name = "seq_20000";
    let seq_20000_truncated_file_name = "seq_20000_truncated";
    let seq_1000_file_name = "seq_1000";
    // gvnix: `seq` output written directly (see `seq` above).
    fixtures.write(seq_20000_file_name, &seq(1, 20_000));
    // Create a file the same as seq_20000 except for the final terminating endline.
    fixtures.write(seq_20000_truncated_file_name, &seq_no_final_nl(1, 20_000));
    fixtures.write(seq_1000_file_name, &seq(1, 1_000));

    // Now run our tests.
    scene
        .ucmd()
        .args(&["-n", "-19000", seq_20000_file_name])
        .succeeds()
        .stdout_only_fixture(seq_1000_file_name);

    scene
        .ucmd()
        .args(&["-n", "-20000", seq_20000_file_name])
        .succeeds()
        .stdout_only_fixture("emptyfile.txt");

    scene
        .ucmd()
        .args(&["-n", "-20001", seq_20000_file_name])
        .succeeds()
        .stdout_only_fixture("emptyfile.txt");

    // Confirm correct behavior when the input file doesn't end with a newline.
    scene
        .ucmd()
        .args(&["-n", "-19000", seq_20000_truncated_file_name])
        .succeeds()
        .stdout_only_fixture(seq_1000_file_name);

    scene
        .ucmd()
        .args(&["-n", "-20000", seq_20000_truncated_file_name])
        .succeeds()
        .stdout_only_fixture("emptyfile.txt");

    scene
        .ucmd()
        .args(&["-n", "-20001", seq_20000_truncated_file_name])
        .succeeds()
        .stdout_only_fixture("emptyfile.txt");
}

// The two `test_validate_stdin_offset_*` tests below are the reason `CONTRACT_REQUEST.md`
// §1 asked for a put-back on the stage input: they check the file offset a run leaves on a
// seekable stdin. api-0.14 gives the applet that (`ChunkIter::unread`, and the core giving
// back what it read ahead at the end of a stage), so they are ported as upstream wrote them.

/// What the next reader of the same descriptor would get (upstream's `file_shadow`).
#[cfg(unix)]
fn read_rest(f: &mut std::fs::File) -> Vec<u8> {
    use std::io::Read;
    let mut v = Vec::new();
    f.read_to_end(&mut v).unwrap();
    v
}

#[cfg(all(
    not(target_vendor = "apple"),
    not(target_os = "android"),
    not(target_os = "freebsd"),
    not(target_os = "openbsd"),
    not(windows)
))]
#[test]
fn test_validate_stdin_offset_lines() {
    // gvnix: upstream's `wasi_runner` cfg_attr is dropped (gvnix has no WASI target), and the
    // `seq` fixtures are written as bytes: there is no `seq` beside the test binary.
    let scene = TestScenario::new(util_name!());
    let fixtures = &scene.fixtures;

    // Test 1 - Print the first n lines
    fixtures.write("f1", "a\nb\nc\n");
    let file = fixtures.open("f1");
    let mut file_shadow = file.try_clone().unwrap();
    scene
        .ucmd()
        .args(&["-n", "1"])
        .set_stdin(file)
        .succeeds()
        .stdout_only("a\n");
    assert_eq!(read_rest(&mut file_shadow), b"b\nc\n");

    // Test 2 - Print all-but the last n lines
    fixtures.write("f2", "a\nb\nc\n");
    let file = fixtures.open("f2");
    let mut file_shadow = file.try_clone().unwrap();
    scene
        .ucmd()
        .args(&["-n", "-1"])
        .set_stdin(file)
        .succeeds()
        .stdout_only("a\nb\n");
    assert_eq!(read_rest(&mut file_shadow), b"c\n");

    // Test 3 - Print all but the last n lines, large input file.
    let all = seq(1, 20_000);
    let first_1000 = seq(1, 1_000);
    let last_19000 = seq(1_001, 20_000);
    fixtures.write("seq_20000", &all);
    let file = fixtures.open("seq_20000");
    let mut file_shadow = file.try_clone().unwrap();
    scene
        .ucmd()
        .args(&["-n", "-19000"])
        .set_stdin(file)
        .succeeds()
        .stdout_only_bytes(first_1000.as_bytes());
    assert_eq!(read_rest(&mut file_shadow), last_19000.as_bytes());
}

#[cfg(all(
    not(target_vendor = "apple"),
    not(target_os = "android"),
    not(target_os = "freebsd"),
    not(target_os = "openbsd"),
    not(windows)
))]
#[test]
fn test_validate_stdin_offset_bytes() {
    // gvnix: as above. Test 1 is also the only automated check that a first-N-bytes copy
    // asks the input for no more than the count: the descriptor must be left at byte 2.
    let scene = TestScenario::new(util_name!());
    let fixtures = &scene.fixtures;

    // Test 1 - Print the first n bytes
    fixtures.write("f1", "abc\ndef\n");
    let file = fixtures.open("f1");
    let mut file_shadow = file.try_clone().unwrap();
    scene
        .ucmd()
        .args(&["-c", "2"])
        .set_stdin(file)
        .succeeds()
        .stdout_only("ab");
    assert_eq!(read_rest(&mut file_shadow), b"c\ndef\n");

    // Test 2 - Print all-but the last n bytes
    fixtures.write("f2", "abc\ndef\n");
    let file = fixtures.open("f2");
    let mut file_shadow = file.try_clone().unwrap();
    scene
        .ucmd()
        .args(&["-c", "-3"])
        .set_stdin(file)
        .succeeds()
        .stdout_only("abc\nd");
    assert_eq!(read_rest(&mut file_shadow), b"ef\n");

    // Test 3 - Print all-but the last n bytes, n=0 (i.e. print everything)
    fixtures.write("f3", "abc\ndef\n");
    let file = fixtures.open("f3");
    let mut file_shadow = file.try_clone().unwrap();
    scene
        .ucmd()
        .args(&["-c", "-0"])
        .set_stdin(file)
        .succeeds()
        .stdout_only("abc\ndef\n");
    assert_eq!(read_rest(&mut file_shadow), b"");

    // Test 4 - Print all but the last n bytes, large input file.
    let all = seq(1, 20_000);
    let first_19000 = seq(1, 19_000);
    let last_part = seq(19_001, 20_000);
    fixtures.write("seq_20000", &all);
    fixtures.write("seq_19001_20000", &last_part);
    let last_len = fixtures.open("seq_19001_20000").metadata().unwrap().len();
    let file = fixtures.open("seq_20000");
    let mut file_shadow = file.try_clone().unwrap();
    scene
        .ucmd()
        .args(&["-c", &format!("-{last_len}")])
        .set_stdin(file)
        .succeeds()
        .stdout_only_bytes(first_19000.as_bytes());
    assert_eq!(read_rest(&mut file_shadow), last_part.as_bytes());
}

/// gvnix: not upstream's. A pipe whose bytes are already there before the command starts, so
/// the read-ahead case has no race (upstream's `pipe_in` writes while the command runs).
#[cfg(unix)]
fn filled_pipe(data: &[u8]) -> std::process::Stdio {
    use std::io::Write;
    let (r, mut w) = std::io::pipe().expect("pipe");
    w.write_all(data).expect("write to the pipe");
    drop(w);
    std::process::Stdio::from(r)
}

#[cfg(unix)]
#[test]
fn test_dash_twice_from_a_pipe_lines() {
    // gvnix: not upstream's — the golden pair for a *seekable* stdin is `head-dash-twice`.
    // A pipe cannot be seeked back, so what `-n 1` read past the first line is gone, and
    // the second operand sees EOF. GNU over a pipe does the same (`lseek` fails with
    // ESPIPE); `head -n 1 - - < f` prints the second line, pinned by that test 1 above.
    new_ucmd!()
        .args(&["-n", "1", "-", "-"])
        .set_stdin(filled_pipe(b"a\nb\n"))
        .succeeds()
        .stdout_is("==> standard input <==\na\n\n==> standard input <==\n");
}

#[cfg(unix)]
#[test]
fn test_dash_twice_from_a_pipe_bytes() {
    // gvnix: not upstream's. `-c 1` asks the input for one byte, so the next operand starts
    // at byte 1: `printf abc | head -c 1 - -` prints a, then b (NOTES.md).
    new_ucmd!()
        .args(&["-c", "1", "-", "-"])
        .set_stdin(filled_pipe(b"abc"))
        .succeeds()
        .stdout_is("==> standard input <==\na\n==> standard input <==\nb");
}

#[cfg(all(
    not(target_vendor = "apple"),
    not(target_os = "android"),
    not(target_os = "freebsd"),
    not(target_os = "openbsd"),
    not(windows)
))]
#[test]
fn test_read_backwards_bytes_proc_fs_version() {
    let ts = TestScenario::new(util_name!());

    let args = ["-c", "-1", "/proc/version"];
    let result = ts.ucmd().args(&args).succeeds();
    assert!(!result.stdout().is_empty());
}

#[cfg(all(
    not(target_vendor = "apple"),
    not(target_os = "android"),
    not(target_os = "freebsd"),
    not(target_os = "openbsd"),
    not(windows)
))]
#[test]
fn test_read_backwards_bytes_proc_fs_modules() {
    let ts = TestScenario::new(util_name!());

    let args = ["-c", "-1", "/proc/modules"];
    let result = ts.ucmd().args(&args).succeeds();

    // Only expect output if the file is not empty, e.g. it is empty in default WSL2.
    if !ts.fixtures.read("/proc/modules").is_empty() {
        assert!(!result.stdout().is_empty());
    }
}

#[cfg(all(
    not(target_vendor = "apple"),
    not(target_os = "android"),
    not(target_os = "freebsd"),
    not(target_os = "openbsd"),
    not(windows)
))]
#[test]
fn test_read_backwards_lines_proc_fs_modules() {
    let ts = TestScenario::new(util_name!());

    let args = ["--lines", "-1", "/proc/modules"];
    let result = ts.ucmd().args(&args).succeeds();

    // Only expect output if the file is not empty, e.g. it is empty in default WSL2.
    if !ts.fixtures.read("/proc/modules").is_empty() {
        assert!(!result.stdout().is_empty());
    }
}

#[cfg(all(
    not(target_vendor = "apple"),
    not(target_os = "android"),
    not(target_os = "freebsd"),
    not(target_os = "openbsd"),
    not(windows)
))]
#[test]
fn test_read_backwards_bytes_sys_kernel_profiling() {
    let ts = TestScenario::new(util_name!());
    // in case the kernel was not built with profiling support, e.g. WSL
    if !ts.fixtures.file_exists("/sys/kernel/profiling") {
        println!("test skipped: /sys/kernel/profiling does not exist");
        return;
    }
    let args = ["-c", "-1", "/sys/kernel/profiling"];
    let result = ts.ucmd().args(&args).succeeds();
    let stdout_str = result.stdout_str();
    assert_eq!(stdout_str.len(), 1);
    assert!(stdout_str == "0" || stdout_str == "1");
}

#[test]
fn test_value_too_large() {
    // gvnix: GNU refuses a count above `uintmax_t`; the pinned upstream saturates it and
    // succeeds. Measured with `cargo xtask gnu-run head -- -n <n> lorem_ipsum.txt`.
    const MAX: u64 = u64::MAX;

    new_ucmd!()
        .args(&["-n", format!("{MAX}0").as_str(), "lorem_ipsum.txt"])
        .fails_with_code(1)
        .stderr_is(format!(
            "head: invalid number of lines: ‘{MAX}0’: Value too large for defined data type\n"
        ));
}

#[test]
fn test_all_but_last_lines_huge_count_does_not_panic() {
    // https://github.com/uutils/coreutils/issues/12836
    // gvnix: GNU's answer is an error message (the count does not fit `uintmax_t`), and no
    // output; nothing is read and nothing is allocated for the count (08 §2).
    new_ucmd!()
        .args(&["-n=-116265256266241262252526", "lorem_ipsum.txt"])
        .fails_with_code(1)
        .no_stdout()
        .stderr_is("head: invalid number of lines: ‘=-116265256266241262252526’\n");
}

#[test]
fn test_all_but_last_bytes_huge_count_does_not_panic() {
    // https://github.com/uutils/coreutils/issues/12837
    // gvnix: see the note in `test_all_but_last_lines_huge_count_does_not_panic`.
    new_ucmd!()
        .args(&["-c=-116265256266241262252526", "lorem_ipsum.txt"])
        .fails_with_code(1)
        .no_stdout()
        .stderr_is("head: invalid number of bytes: ‘=-116265256266241262252526’\n");
}

#[test]
fn test_all_but_last_lines() {
    new_ucmd!()
        .args(&["-n", "-15", "lorem_ipsum.txt"])
        .succeeds()
        .stdout_is_fixture("lorem_ipsum_backwards_15_lines.expected");
}

#[cfg(any(target_os = "linux", target_os = "freebsd", target_os = "netbsd"))]
#[test]
fn test_write_to_dev_full() {
    use std::fs::OpenOptions;

    for append in [true, false] {
        {
            let dev_full = OpenOptions::new()
                .write(true)
                .append(append)
                .open("/dev/full")
                .unwrap();

            // gvnix: the core reports a failed stdout write (04 §4), in its own wording; the
            // status and the errno text are GNU's.
            new_ucmd!()
                .pipe_in_fixture(INPUT)
                .set_stdout(dev_full)
                .fails()
                .code_is(1)
                .stderr_contains("No space left on device");
        }
    }
}

#[test]
#[cfg(target_os = "linux")]
fn test_head_non_utf8_paths() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    // Create a test file with non-UTF-8 bytes in the name
    let non_utf8_bytes = b"test_\xFF\xFE.txt";
    let non_utf8_name = OsStr::from_bytes(non_utf8_bytes);

    std::fs::write(at.plus(non_utf8_name), "line1\nline2\nline3\n").unwrap();

    let result = scene.ucmd().arg(non_utf8_name).succeeds();

    let output = result.stdout_str_lossy();
    assert!(output.contains("line1"));
    assert!(output.contains("line2"));
    assert!(output.contains("line3"));
}

// Test that head handles non-UTF-8 file names without crashing

#[test]
fn test_do_not_attempt_to_read_a_directory() {
    new_ucmd!()
        .arg(".")
        .fails_with_code(1)
        .stderr_contains("error reading '.'");
}

/// Regression test for https://github.com/uutils/coreutils/issues/12215
/// `head -c0 <directory>` should succeed (nothing to read), matching GNU.
#[test]
fn test_zero_bytes_on_directory_succeeds() {
    new_ucmd!().args(&["-c", "0", "."]).succeeds().no_output();
}

/// `head -n0 <directory>` should also succeed.
#[test]
fn test_zero_lines_on_directory_succeeds() {
    new_ucmd!().args(&["-n", "0", "."]).succeeds().no_output();
}

/// GNU `head` prints the `==> name <==` header for every file argument
/// (including directories) when invoked with multiple files. With non-zero
/// output, directories also produce an "Is a directory" error after the
/// header.
#[cfg(not(windows))]
#[test]
fn test_directory_header_with_multiple_files() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    at.mkdir("d");
    at.write("f", "hello\n");
    ts.ucmd()
        .args(&["-c", "5", "d", "f"])
        .fails_with_code(1)
        .stdout_is("==> d <==\n\n==> f <==\nhello")
        .stderr_contains("Is a directory");
}

/// With `-c 0` (zero output), the directory header is still printed but no
/// error is emitted.
#[cfg(not(windows))]
#[test]
fn test_directory_header_with_multiple_files_zero_output() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    at.mkdir("d");
    at.write("f", "hello\n");
    ts.ucmd()
        .args(&["-c", "0", "d", "f"])
        .succeeds()
        .stdout_is("==> d <==\n\n==> f <==\n")
        .no_stderr();
}

/// GNU `head` prints the `==> name <==` header only after the file is
/// successfully opened. A file that exists but cannot be opened (e.g. no read
/// permission) must therefore produce only an error and no header.
#[cfg(unix)]
#[test]
fn test_unreadable_file_prints_no_header() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    at.write("unreadable", "secret\n");
    at.write("readable", "hello\n");
    at.set_mode("unreadable", 0o000);

    // Running as root bypasses permission checks, so the open would succeed.
    if std::fs::File::open(at.plus("unreadable")).is_ok() {
        return;
    }

    ts.ucmd()
        .args(&["-c", "5", "unreadable", "readable"])
        .fails_with_code(1)
        .stdout_is("==> readable <==\nhello")
        .stdout_does_not_contain("==> unreadable <==")
        .stderr_contains("cannot open 'unreadable' for reading: Permission denied");
}

/// Regression for #13887: writing the `==> filename <==` verbose header to a
/// full/closed stdout must surface the write error instead of panicking inside
/// `print_verbatim(...).unwrap()`. A filename longer than the stdout buffer
/// forces the header write to flush mid-write so the failure surfaces inside
/// the filename write rather than at the next checked one.
#[test]
#[cfg(target_os = "linux")]
fn test_verbose_header_write_error_long_filename() {
    use std::fs::File;

    let dev_full =
        File::create("/dev/full").expect("Failed to open /dev/full - test must run on Linux");

    let long_path = format!("/dev/{}null", "./".repeat(512));

    new_ucmd!()
        .arg("-v")
        .arg(long_path)
        .set_stdout(dev_full)
        .fails()
        .code_is(1)
        .stderr_contains("No space left on device");
}

/// Regression for #11972: head must reject directories detected on the
/// open fd, not via a separate `Path::is_dir()` call. A symlink that
/// resolves to a directory must still be rejected — verifying the fd
/// check survives an indirection.
#[test]
#[cfg(unix)]
fn test_head_rejects_directory_through_symlink() {
    use std::os::unix::fs::symlink;

    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    at.mkdir("real_dir");
    symlink("real_dir", at.plus("link_to_dir")).unwrap();

    scene
        .ucmd()
        .arg("link_to_dir")
        .fails_with_code(1)
        .stderr_contains("Is a directory");
}

/// Regression for #11972: a symlink that points to a regular file must
/// still be readable by head (the fd-based check must distinguish the
/// fd's mode, not the symlink's).
#[test]
#[cfg(unix)]
fn test_head_follows_symlink_to_regular_file() {
    use std::os::unix::fs::symlink;

    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    at.write("regular", "hello\n");
    symlink("regular", at.plus("link_to_regular")).unwrap();

    scene
        .ucmd()
        .arg("link_to_regular")
        .succeeds()
        .stdout_is("hello\n");
}

// gvnix: the `diagnostics` module of the upstream test file is behind uutils'
// `feat_diagnostics` feature and checks the snippet it prints for a bad value. GNU 9.4
// prints no snippet, so three of its tests are excluded (UPSTREAM.md); the fourth,
// `test_plain_message_when_stderr_is_a_pipe`, is the plain message every run gets, and it
// is ported here with GNU's quoting.
#[test]
fn test_plain_message_when_stderr_is_a_pipe() {
    new_ucmd!()
        .args(&["-c", "1fb", "/dev/null"])
        .fails_with_code(1)
        .stderr_is("head: invalid number of bytes: ‘1fb’\n");
}

#[test]
fn test_invalid_count_keeps_its_leading_zeros() {
    // Leading zeros are stripped only so the count is read as decimal rather
    // than octal. That is internal, so GNU still names the argument as typed.
    new_ucmd!()
        .args(&["-c", "0fb", "/dev/null"])
        .fails_with_code(1)
        .stderr_is("head: invalid number of bytes: ‘0fb’\n");
    new_ucmd!()
        .args(&["-n", "00x", "/dev/null"])
        .fails_with_code(1)
        .stderr_is("head: invalid number of lines: ‘00x’\n");
}

#[test]
fn test_lowercase_multiplier_suffixes_rejected() {
    // GNU accepts a lowercase suffix only for "k" and "m"; every other
    // multiplier must be uppercase. "b" is bare-only (no B/iB/D form).
    for suffix in ["g", "t", "p", "e", "z", "y", "r", "q"] {
        new_ucmd!()
            .args(&["-c", &format!("2{suffix}")])
            .fails_with_code(1)
            .stderr_is(format!("head: invalid number of bytes: ‘2{suffix}’\n"));
        new_ucmd!()
            .args(&["-n", &format!("2{suffix}")])
            .fails_with_code(1)
            .stderr_is(format!("head: invalid number of lines: ‘2{suffix}’\n"));
    }
}

#[test]
fn test_accepted_multiplier_suffixes() {
    // gvnix: "R" and "Q" are valid suffix *names* but every value with them is above
    // `uintmax_t`, which GNU refuses (the pinned upstream saturates and succeeds).
    for suffix in [
        "b", "k", "m", "K", "M", "G", "T", "P", "E", "kB", "KiB", "kD", "MiB", "GB",
    ] {
        new_ucmd!()
            .args(&["-c", &format!("1{suffix}")])
            .pipe_in("x")
            .ignore_stdin_write_error()
            .succeeds();
    }
    for suffix in ["Z", "Y", "R", "Q"] {
        new_ucmd!()
            .args(&["-c", &format!("1{suffix}")])
            .fails_with_code(1)
            .stderr_is(format!(
                "head: invalid number of bytes: ‘1{suffix}’: Value too large for defined data type\n"
            ));
    }
}
