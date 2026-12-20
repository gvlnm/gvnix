//! Upstream tests ported from uutils-coreutils `tests/by-util/test_fold.rs` (08 §4 step
//! 9.2). Run with `cargo xtask uutils-tests fold`.
//!
//! Every test of an in-scope flag is ported under its upstream name. The nine tests of
//! `-c/--characters` are not: that option does not exist in GNU coreutils 9.4 (`fold -c`
//! is `invalid option -- 'c'`), so it is out of scope for this applet; they are listed
//! under "Excluded upstream tests" in UPSTREAM.md. Where upstream's *expectation* is what
//! uutils does rather than what the pinned GNU does — display widths, zero-width bytes,
//! keeping a character whole — the test is ported with the expectation measured from the
//! reference, and the reason is in the comment above it and in UPSTREAM.md.

use gvnix_test::util::TestScenario;
use gvnix_test::{new_ucmd, util_name};

/// Our reader's chunk size (`READ_SIZE` in `crates/gvnix-applet-api/src/input.rs`).
/// Upstream computes its buffer boundary from `BufReader`'s capacity; ours is a constant
/// of the stage, and the ported boundary test uses it.
const READ_SIZE: usize = 128 * 1024;

/// What the pinned GNU does with an input that contains no tab, backspace or carriage
/// return — every byte is one column, an input newline ends a line, nothing is added at the
/// end (checked against the reference binary for each input used with it here).
///
/// The tests that uutils computes with `unicode_width` use this instead of their
/// character-counting helper, because GNU 9.4 counts bytes: see the comment above each.
fn fold_bytes_reference(input: &[u8], width: usize) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::with_capacity(input.len() + input.len() / width + 1);
    let mut col = 0usize;
    for &b in input {
        if b == b'\n' {
            out.push(b'\n');
            col = 0;
            continue;
        }
        if col + 1 > width {
            out.push(b'\n');
            col = 0;
        }
        out.push(b);
        col += 1;
    }
    out
}

fn newline_count(bytes: &[u8]) -> usize {
    bytes.iter().filter(|&&b| b == b'\n').count()
}

#[test]
fn test_invalid_arg() {
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}

#[test]
fn test_default_80_column_wrap() {
    new_ucmd!()
        .arg("lorem_ipsum.txt")
        .succeeds()
        .stdout_is_fixture("lorem_ipsum_80_column.expected");
}

#[test]
fn test_40_column_hard_cutoff() {
    new_ucmd!()
        .args(&["-w", "40", "lorem_ipsum.txt"])
        .succeeds()
        .stdout_is_fixture("lorem_ipsum_40_column_hard.expected");
}

#[test]
fn test_40_column_word_boundary() {
    new_ucmd!()
        .args(&["-s", "-w", "40", "lorem_ipsum.txt"])
        .succeeds()
        .stdout_is_fixture("lorem_ipsum_40_column_word.expected");
}

#[test]
fn test_default_wrap_with_newlines() {
    new_ucmd!()
        .arg("lorem_ipsum_new_line.txt")
        .succeeds()
        .stdout_is_fixture("lorem_ipsum_new_line_80_column.expected");
}

#[test]
fn test_wide_characters_in_column_mode() {
    // uutils counts display columns here; the pinned GNU counts bytes in this mode too
    // (`adjust_column` has no width function), so the expectation is the reference's.
    let wide = "\u{B250}";
    let input = format!("{wide}{wide}{wide}\n");
    new_ucmd!()
        .args(&["-w", "5"])
        .pipe_in(input.clone())
        .succeeds()
        .stdout_is_bytes(fold_bytes_reference(input.as_bytes(), 5));
}

#[test]
fn test_multiple_wide_characters_in_column_mode() {
    // 50 fullwidth characters are 150 bytes; the reference wraps every 10 bytes.
    let wide = '\u{FF1A}';
    let mut input = wide.to_string().repeat(50);
    input.push('\n');

    new_ucmd!()
        .args(&["-w", "10"])
        .pipe_in(input.clone())
        .succeeds()
        .stdout_is_bytes(fold_bytes_reference(input.as_bytes(), 10));
}

#[test]
fn test_fold_preserves_invalid_utf8_sequences() {
    let bad_input: &[u8] = b"\xC3|\xED\xBA\xAD|\x00|\x89|\xED\xA6\xBF\xED\xBF\xBF\n";

    new_ucmd!()
        .pipe_in(bad_input.to_vec())
        .succeeds()
        .stdout_is_bytes(bad_input);
}

#[test]
fn test_fold_preserves_incomplete_utf8_at_eof() {
    let trailing_byte: &[u8] = b"\xC3";

    new_ucmd!()
        .pipe_in(trailing_byte.to_vec())
        .succeeds()
        .stdout_is_bytes(trailing_byte);
}

#[test]
fn test_zero_width_bytes_in_column_mode() {
    // uutils gives NUL zero width and never wraps; the reference counts one column per
    // byte, so 2 × our read buffer wraps every 80 bytes. Measured with the pinned binary.
    let len = READ_SIZE * 2;
    let input = vec![0u8; len];

    new_ucmd!()
        .pipe_in(input.clone())
        .succeeds()
        .stdout_is_bytes(fold_bytes_reference(&input, 80));
}

#[test]
fn test_zero_width_spaces_in_column_mode() {
    // as `test_zero_width_bytes_in_column_mode`: U+200B is three bytes and each counts.
    let len = READ_SIZE * 2;
    let input = "\u{200B}".repeat(len);

    new_ucmd!()
        .pipe_in(input.clone())
        .succeeds()
        .stdout_is_bytes(fold_bytes_reference(input.as_bytes(), 80));
}

#[test]
fn test_zero_width_bytes_from_file() {
    // upstream's second half runs `--characters`, which GNU 9.4 does not have (excluded,
    // see UPSTREAM.md). The default-mode half is kept with the reference's expectation.
    let len = READ_SIZE * 2;
    let input = vec![0u8; len];

    let ts = TestScenario::new(util_name!());
    let path = "zeros.bin";
    ts.fixtures.write_bytes(path, &input);

    ts.ucmd()
        .arg(path)
        .succeeds()
        .stdout_is_bytes(fold_bytes_reference(&input, 80));
}

#[test]
fn test_zero_width_spaces_from_file() {
    let len = READ_SIZE * 2;
    let input = "\u{200B}".repeat(len);

    let ts = TestScenario::new(util_name!());
    let path = "zero-width.txt";
    ts.fixtures.write(path, &input);

    ts.ucmd()
        .arg(path)
        .succeeds()
        .stdout_is_bytes(fold_bytes_reference(input.as_bytes(), 80));
}

#[test]
fn test_zero_width_data_line_counts() {
    // The `--characters` halves are dropped (out of scope). The reference wraps both of
    // these every 80 bytes, which is the point: in 9.4 neither a NUL nor a zero-width
    // character is width 0.
    let len = READ_SIZE * 2;

    let zero_bytes = vec![0u8; len];
    let column_bytes = new_ucmd!().pipe_in(zero_bytes.clone()).succeeds();
    assert_eq!(
        newline_count(column_bytes.stdout()),
        (len - 1) / 80,
        "the reference counts one column per NUL byte",
    );

    let zero_width_spaces = "\u{200B}".repeat(len);
    let column_spaces = new_ucmd!().pipe_in(zero_width_spaces.clone()).succeeds();
    assert_eq!(
        newline_count(column_spaces.stdout()),
        (len * 3 - 1) / 80,
        "three bytes per character, one column per byte",
    );
}

#[cfg(unix)]
#[test]
fn test_fold_reports_no_space_left_on_dev_full() {
    use std::fs::OpenOptions;
    use std::process::Stdio;

    for &byte in &[b'\n', b'\0', 0xC3u8] {
        let dev_full = OpenOptions::new()
            .write(true)
            .open("/dev/full")
            .expect("/dev/full must exist on supported targets");

        new_ucmd!()
            .pipe_in(vec![byte; 1024])
            .set_stdout(Stdio::from(dev_full))
            .fails()
            .stderr_contains("No space left");
    }
}

#[test]
fn test_should_preserve_empty_line_without_final_newline() {
    new_ucmd!()
        .arg("-w2")
        .pipe_in("12\n\n34")
        .succeeds()
        .stdout_is("12\n\n34");
}

#[test]
fn test_should_preserve_empty_line_and_final_newline() {
    new_ucmd!()
        .arg("-w2")
        .pipe_in("12\n\n34\n")
        .succeeds()
        .stdout_is("12\n\n34\n");
}

#[test]
fn test_should_preserve_empty_lines() {
    new_ucmd!().pipe_in("\n").succeeds().stdout_is("\n");

    new_ucmd!()
        .arg("-w1")
        .pipe_in("0\n1\n\n2\n\n\n")
        .succeeds()
        .stdout_is("0\n1\n\n2\n\n\n");
}

#[test]
fn test_word_boundary_split_should_preserve_empty_lines() {
    new_ucmd!()
        .arg("-s")
        .pipe_in("\n")
        .succeeds()
        .stdout_is("\n");

    new_ucmd!()
        .args(&["-w1", "-s"])
        .pipe_in("0\n1\n\n2\n\n\n")
        .succeeds()
        .stdout_is("0\n1\n\n2\n\n\n");
}

#[test]
fn test_should_not_add_newline_when_line_less_than_fold() {
    new_ucmd!().pipe_in("1234").succeeds().stdout_is("1234");
}

#[test]
fn test_should_not_add_newline_when_line_longer_than_fold() {
    new_ucmd!()
        .arg("-w2")
        .pipe_in("1234")
        .succeeds()
        .stdout_is("12\n34");
}

#[test]
fn test_should_not_add_newline_when_line_equal_to_fold() {
    new_ucmd!()
        .arg("-w1")
        .pipe_in(" ")
        .succeeds()
        .stdout_is(" ");
}

#[test]
fn test_should_preserve_final_newline_when_line_less_than_fold() {
    new_ucmd!().pipe_in("1234\n").succeeds().stdout_is("1234\n");
}

#[test]
fn test_should_preserve_final_newline_when_line_longer_than_fold() {
    new_ucmd!()
        .arg("-w2")
        .pipe_in("1234\n")
        .succeeds()
        .stdout_is("12\n34\n");
}

#[test]
fn test_should_preserve_final_newline_when_line_equal_to_fold() {
    new_ucmd!()
        .arg("-w2")
        .pipe_in("1\n")
        .succeeds()
        .stdout_is("1\n");
}

#[test]
fn test_single_tab_should_not_add_extra_newline() {
    new_ucmd!()
        .arg("-w1")
        .pipe_in("\t")
        .succeeds()
        .stdout_is("\t");
}

#[test]
fn test_initial_tab_counts_as_8_columns() {
    new_ucmd!()
        .arg("-w8")
        .pipe_in("\t1")
        .succeeds()
        .stdout_is("\t\n1");
}

#[test]
fn test_tab_should_advance_to_next_tab_stop() {
    // tab advances the column count to the next tab stop, i.e. the width
    // of the tab varies based on the leading text
    new_ucmd!()
        .args(&["-w8", "tab_stops.input"])
        .succeeds()
        .stdout_is_fixture("tab_stops_w8.expected");
}

#[test]
fn test_all_tabs_should_advance_to_next_tab_stops() {
    new_ucmd!()
        .args(&["-w16", "tab_stops.input"])
        .succeeds()
        .stdout_is_fixture("tab_stops_w16.expected");
}

#[test]
fn test_fold_before_tab_with_narrow_width() {
    new_ucmd!()
        .arg("-w7")
        .pipe_in("a\t1")
        .succeeds()
        .stdout_is("a\n\t\n1");
}

#[test]
fn test_fold_at_word_boundary() {
    new_ucmd!()
        .args(&["-w4", "-s"])
        .pipe_in("one two")
        .succeeds()
        .stdout_is("one \ntwo");
}

#[test]
fn test_fold_at_leading_word_boundary() {
    new_ucmd!()
        .args(&["-w3", "-s"])
        .pipe_in(" aaa")
        .succeeds()
        .stdout_is(" \naaa");
}

#[test]
fn test_fold_at_word_boundary_preserve_final_newline() {
    new_ucmd!()
        .args(&["-w4", "-s"])
        .pipe_in("one two\n")
        .succeeds()
        .stdout_is("one \ntwo\n");
}

#[test]
fn test_fold_at_tab() {
    new_ucmd!()
        .arg("-w8")
        .pipe_in("a\tbbb\n")
        .succeeds()
        .stdout_is("a\t\nbbb\n");
}

#[test]
fn test_fold_after_tab() {
    new_ucmd!()
        .arg("-w10")
        .pipe_in("a\tbbb\n")
        .succeeds()
        .stdout_is("a\tbb\nb\n");
}

#[test]
fn test_fold_at_tab_as_word_boundary() {
    new_ucmd!()
        .args(&["-w8", "-s"])
        .pipe_in("a\tbbb\n")
        .succeeds()
        .stdout_is("a\t\nbbb\n");
}

#[test]
fn test_fold_after_tab_as_word_boundary() {
    new_ucmd!()
        .args(&["-w10", "-s"])
        .pipe_in("a\tbbb\n")
        .succeeds()
        .stdout_is("a\t\nbbb\n");
}

#[test]
fn test_fold_at_word_boundary_only_whitespace() {
    new_ucmd!()
        .args(&["-w2", "-s"])
        .pipe_in("    ")
        .succeeds()
        .stdout_is("  \n  ");
}

#[test]
fn test_fold_at_word_boundary_only_whitespace_preserve_final_newline() {
    new_ucmd!()
        .args(&["-w2", "-s"])
        .pipe_in("    \n")
        .succeeds()
        .stdout_is("  \n  \n");
}

#[test]
fn test_backspace_should_be_preserved() {
    new_ucmd!().pipe_in("\x08").succeeds().stdout_is("\x08");
}

#[test]
fn test_backspaced_char_should_be_preserved() {
    new_ucmd!().pipe_in("x\x08").succeeds().stdout_is("x\x08");
}

#[test]
fn test_backspace_should_decrease_column_count() {
    new_ucmd!()
        .arg("-w2")
        .pipe_in("1\x08345")
        .succeeds()
        .stdout_is("1\x0834\n5");
}

#[test]
fn test_backspace_should_not_decrease_column_count_past_zero() {
    new_ucmd!()
        .arg("-w2")
        .pipe_in("1\x08\x083456")
        .succeeds()
        .stdout_is("1\x08\x0834\n56");
}

#[test]
fn test_backspace_is_not_word_boundary() {
    new_ucmd!()
        .args(&["-w10", "-s"])
        .pipe_in("foobar\x086789abcdef")
        .succeeds()
        .stdout_is("foobar\x086789a\nbcdef"); // spell-checker:disable-line
}

#[test]
fn test_carriage_return_should_be_preserved() {
    new_ucmd!().pipe_in("\r").succeeds().stdout_is("\r");
}

#[test]
fn test_carriage_return_overwritten_char_should_be_preserved() {
    new_ucmd!().pipe_in("x\ry").succeeds().stdout_is("x\ry");
}

#[test]
fn test_carriage_return_should_reset_column_count() {
    new_ucmd!()
        .arg("-w6")
        .pipe_in("12345\r123456789abcdef")
        .succeeds()
        .stdout_is("12345\r123456\n789abc\ndef");
}

#[test]
fn test_carriage_return_is_not_word_boundary() {
    new_ucmd!()
        .args(&["-w6", "-s"])
        .pipe_in("fizz\rbuzz\rfizzbuzz") // spell-checker:disable-line
        .succeeds()
        .stdout_is("fizz\rbuzz\rfizzbu\nzz"); // spell-checker:disable-line
}

#[test]
fn test_bytewise_should_preserve_empty_line_without_final_newline() {
    new_ucmd!()
        .args(&["-w2", "-b"])
        .pipe_in("123\n\n45")
        .succeeds()
        .stdout_is("12\n3\n\n45");
}

#[test]
fn test_bytewise_should_preserve_empty_line_and_final_newline() {
    new_ucmd!()
        .args(&["-w2", "-b"])
        .pipe_in("12\n\n34\n")
        .succeeds()
        .stdout_is("12\n\n34\n");
}

#[test]
fn test_bytewise_should_preserve_empty_lines() {
    new_ucmd!()
        .arg("-b")
        .pipe_in("\n")
        .succeeds()
        .stdout_is("\n");

    new_ucmd!()
        .args(&["-w1", "-b"])
        .pipe_in("0\n1\n\n2\n\n\n")
        .succeeds()
        .stdout_is("0\n1\n\n2\n\n\n");
}

#[test]
fn test_bytewise_word_boundary_split_should_preserve_empty_lines() {
    new_ucmd!()
        .args(&["-s", "-b"])
        .pipe_in("\n")
        .succeeds()
        .stdout_is("\n");

    new_ucmd!()
        .args(&["-w1", "-s", "-b"])
        .pipe_in("0\n1\n\n2\n\n\n")
        .succeeds()
        .stdout_is("0\n1\n\n2\n\n\n");
}

#[test]
fn test_bytewise_should_not_add_newline_when_line_less_than_fold() {
    new_ucmd!()
        .arg("-b")
        .pipe_in("1234")
        .succeeds()
        .stdout_is("1234");
}

#[test]
fn test_bytewise_should_not_add_newline_when_line_longer_than_fold() {
    new_ucmd!()
        .args(&["-w2", "-b"])
        .pipe_in("1234")
        .succeeds()
        .stdout_is("12\n34");
}

#[test]
fn test_bytewise_should_not_add_newline_when_line_equal_to_fold() {
    new_ucmd!()
        .args(&["-w1", "-b"])
        .pipe_in(" ")
        .succeeds()
        .stdout_is(" ");
}

#[test]
fn test_bytewise_should_preserve_final_newline_when_line_less_than_fold() {
    new_ucmd!()
        .arg("-b")
        .pipe_in("1234\n")
        .succeeds()
        .stdout_is("1234\n");
}

#[test]
fn test_bytewise_should_preserve_final_newline_when_line_longer_than_fold() {
    new_ucmd!()
        .args(&["-w2", "-b"])
        .pipe_in("1234\n")
        .succeeds()
        .stdout_is("12\n34\n");
}

#[test]
fn test_bytewise_should_preserve_final_newline_when_line_equal_to_fold() {
    new_ucmd!()
        .args(&["-w2", "-b"])
        .pipe_in("1\n")
        .succeeds()
        .stdout_is("1\n");
}

#[test]
fn test_bytewise_single_tab_should_not_add_extra_newline() {
    new_ucmd!()
        .args(&["-w1", "-b"])
        .pipe_in("\t")
        .succeeds()
        .stdout_is("\t");
}

#[test]
fn test_tab_counts_as_one_byte() {
    new_ucmd!()
        .args(&["-w2", "-b"])
        .pipe_in("1\t2\n")
        .succeeds()
        .stdout_is("1\t\n2\n");
}

#[test]
fn test_bytewise_fold_before_tab_with_narrow_width() {
    new_ucmd!()
        .args(&["-w7", "-b"])
        .pipe_in("a\t1")
        .succeeds()
        .stdout_is("a\t1");
}

#[test]
fn test_bytewise_fold_at_word_boundary_only_whitespace() {
    new_ucmd!()
        .args(&["-w2", "-s", "-b"])
        .pipe_in("    ")
        .succeeds()
        .stdout_is("  \n  ");
}

#[test]
fn test_bytewise_fold_at_word_boundary_only_whitespace_preserve_final_newline() {
    new_ucmd!()
        .args(&["-w2", "-s", "-b"])
        .pipe_in("    \n")
        .succeeds()
        .stdout_is("  \n  \n");
}

#[test]
fn test_bytewise_fold_line_of_exactly_width_is_not_folded() {
    // A line that is exactly `width` bytes long already fits, so -s must not
    // break it at its last blank.
    new_ucmd!()
        .args(&["-w7", "-s", "-b"])
        .pipe_in("aaa bbb\nccc ddd\n")
        .succeeds()
        .stdout_is("aaa bbb\nccc ddd\n");
}

#[test]
fn test_bytewise_fold_remainder_of_exactly_width_is_not_folded() {
    // Same, for what is left of a line after a width-driven fold.
    new_ucmd!()
        .args(&["-w7", "-s", "-b"])
        .pipe_in("aaa bbb ccc\n")
        .succeeds()
        .stdout_is("aaa \nbbb ccc\n");
}

#[test]
fn test_bytewise_fold_line_longer_than_width_still_folds() {
    new_ucmd!()
        .args(&["-w7", "-s", "-b"])
        .pipe_in("aaa bbbb\n")
        .succeeds()
        .stdout_is("aaa \nbbbb\n");
}

#[test]
fn test_bytewise_backspace_should_be_preserved() {
    new_ucmd!()
        .arg("-b")
        .pipe_in("\x08")
        .succeeds()
        .stdout_is("\x08");
}

#[test]
fn test_bytewise_backspaced_char_should_be_preserved() {
    new_ucmd!()
        .arg("-b")
        .pipe_in("x\x08")
        .succeeds()
        .stdout_is("x\x08");
}

#[test]
fn test_bytewise_backspace_should_not_decrease_column_count() {
    new_ucmd!()
        .args(&["-w2", "-b"])
        .pipe_in("1\x08345")
        .succeeds()
        .stdout_is("1\x08\n34\n5");
}

#[test]
fn test_bytewise_backspace_is_not_word_boundary() {
    new_ucmd!()
        .args(&["-w10", "-s", "-b"])
        .pipe_in("foobar\x0889abcdef")
        .succeeds()
        .stdout_is("foobar\x0889a\nbcdef"); // spell-checker:disable-line
}

#[test]
fn test_bytewise_carriage_return_should_be_preserved() {
    new_ucmd!()
        .arg("-b")
        .pipe_in("\r")
        .succeeds()
        .stdout_is("\r");
}

#[test]
fn test_bytewise_carriage_return_overwritten_char_should_be_preserved() {
    new_ucmd!()
        .arg("-b")
        .pipe_in("x\ry")
        .succeeds()
        .stdout_is("x\ry");
}

#[test]
fn test_bytewise_carriage_return_should_not_reset_column_count() {
    new_ucmd!()
        .args(&["-w6", "-b"])
        .pipe_in("12345\r123456789abcdef")
        .succeeds()
        .stdout_is("12345\r\n123456\n789abc\ndef");
}

#[test]
fn test_bytewise_carriage_return_is_not_word_boundary() {
    new_ucmd!()
        .args(&["-w6", "-s", "-b"])
        .pipe_in("fizz\rbuzz\rfizzbuzz") // spell-checker:disable-line
        .succeeds()
        .stdout_is("fizz\rb\nuzz\rfi\nzzbuzz"); // spell-checker:disable-line
}

#[cfg(unix)]
#[test]
fn test_bytewise_read_from_pseudo_device() {
    let mut child = new_ucmd!().arg("-b").arg("/dev/zero").run_no_wait();

    child.make_assertion_with_delay(100).is_alive();

    child
        .kill()
        .make_assertion()
        .with_all_output()
        .stdout_contains_bytes(b"\x00\x0a")
        .no_stderr();
}

#[test]
fn test_bytewise_fold_at_read_buffer_boundary() {
    // A fold boundary that lands exactly on the reader's chunk boundary must still insert
    // the fold newline. Our stage hands out at most `READ_SIZE` bytes per call, so folding
    // at `width == READ_SIZE` is the case where the byte after the fold point is not yet
    // buffered (upstream computes the same case from `BufReader`'s capacity).
    let width = READ_SIZE;
    let input = vec![b'a'; width * 2];

    let mut expected = vec![b'a'; width];
    expected.push(b'\n');
    expected.extend(std::iter::repeat_n(b'a', width));

    new_ucmd!()
        .args(&["-b", &format!("-w{width}")])
        .pipe_in(input)
        .succeeds()
        .stdout_is_bytes(expected);
}

#[test]
fn test_continue_after_missing_file() {
    // A nonexistent operand must not abort the run: the surrounding files are
    // still folded, the error is reported on stderr, and the exit status is 1.
    let ts = TestScenario::new(util_name!());
    ts.fixtures.write("first.txt", "hello\n");
    ts.fixtures.write("third.txt", "world\n");

    ts.ucmd()
        .args(&["first.txt", "absent.txt", "third.txt"])
        .fails_with_code(1)
        .stdout_is("hello\nworld\n")
        .stderr_is("fold: absent.txt: No such file or directory\n");
}

#[test]
fn test_obsolete_syntax() {
    new_ucmd!()
        .arg("-5")
        .arg("-s")
        .arg("space_separated_words.txt")
        .succeeds()
        .stdout_is("test1\n \ntest2\n \ntest3\n \ntest4\n \ntest5\n \ntest6\n ");
}

#[test]
fn test_byte_break_at_non_utf8_character() {
    new_ucmd!()
        .arg("-b")
        .arg("-s")
        .arg("-w")
        .arg("40")
        .arg("non_utf8.input")
        .succeeds()
        .stdout_is_fixture_bytes("non_utf8.expected");
}

#[test]
fn test_tab_advances_at_non_utf8_character() {
    new_ucmd!()
        .arg("-w8")
        .arg("non_utf8_tab_stops.input")
        .succeeds()
        .stdout_is_fixture_bytes("non_utf8_tab_stops_w8.expected");
}

#[test]
fn test_all_tab_advances_at_non_utf8_character() {
    new_ucmd!()
        .arg("-w16")
        .arg("non_utf8_tab_stops.input")
        .succeeds()
        .stdout_is_fixture_bytes("non_utf8_tab_stops_w16.expected");
}

#[test]
fn test_combining_characters_nfc() {
    // e acute NFC form (single character): 2 bytes each, and the reference splits them.
    let e_acute_nfc = "\u{00E9}"; // é as single character
    let input = format!("{e_acute_nfc}{e_acute_nfc}{e_acute_nfc}");
    new_ucmd!()
        .arg("-w2")
        .pipe_in(input.clone())
        .succeeds()
        .stdout_is_bytes(fold_bytes_reference(input.as_bytes(), 2));
}

#[test]
fn test_combining_characters_nfd() {
    // e acute NFD form (base + combining acute): the mark's byte is a byte like any
    // other, so the fold lands inside the sequence (measured with the pinned binary).
    let e_acute_nfd = "e\u{0301}"; // e + combining acute accent
    let input = format!("{e_acute_nfd}{e_acute_nfd}{e_acute_nfd}");
    new_ucmd!()
        .arg("-w2")
        .pipe_in(input.clone())
        .succeeds()
        .stdout_is_bytes(fold_bytes_reference(input.as_bytes(), 2));
}

#[test]
fn test_fullwidth_characters() {
    // ｅ is three bytes and counts as three columns in 9.4, not two.
    let e_fullwidth = "\u{FF45}"; // ｅ
    let input = format!("{e_fullwidth}{e_fullwidth}");
    new_ucmd!()
        .arg("-w2")
        .pipe_in(input.clone())
        .succeeds()
        .stdout_is_bytes(fold_bytes_reference(input.as_bytes(), 2));
}

#[test]
fn test_width_zero() {
    new_ucmd!().arg("-w").arg("0").fails_with_code(1).stderr_is(
        "fold: invalid number of columns: \u{2018}0\u{2019}: Numerical result out of range\n",
    );
}

#[test]
fn test_width_invalid() {
    for width in ["xyz", "12x", "12.5", "1 2"] {
        new_ucmd!()
            .arg("-w")
            .arg(width)
            .fails_with_code(1)
            .stderr_is(format!(
                "fold: invalid number of columns: \u{2018}{width}\u{2019}\n"
            ));
    }
}

#[test]
fn test_width_overflow() {
    new_ucmd!()
        .arg("-w")
        .arg("999999999999999999999")
        .fails_with_code(1)
        .stderr_is(
            "fold: invalid number of columns: \u{2018}999999999999999999999\u{2019}: Value too large for defined data type\n",
        );
}
