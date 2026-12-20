//! Upstream tests ported from uutils-coreutils `tests/by-util/test_expand.rs` (08 §4 step
//! 9.2). Run with `cargo xtask uutils-tests expand`.
//!
//! All 46 upstream tests are ported under their upstream names; none is out of scope,
//! because every one of them uses only `-i`, `-t`/`--tabs`, the obsolete `-N` and operands.
//! Two of them, though, assert what uutils computes rather than what the pinned GNU
//! reference does, and are ported with the reference's expectation:
//!
//! * `test_wide_multibyte_char_width` — uutils advances the column by a character's
//!   *display width* (`unicode_width`), GNU 9.4's `expand.c` by its *byte length*: `中\t`
//!   reaches column 3 for GNU, not 2, so the tab pads 5 spaces, not 6 (card §7.1).
//! * `test_tabs_with_invalid_chars` / `test_tabs_with_too_large_size` — the quoted value:
//!   upstream builds its expectation with uucore's `Quotable`, which shell-escapes, while
//!   the reference quotes with `quotearg` in the C.UTF-8 locale. `gvnix-test` pins
//!   `LC_ALL=C.UTF-8` (api-0.71) so the ported tests spell the reference's ‘…’ marks.
//!
//! The tests whose expectation is the reference's are ported verbatim.

use gvnix_test::rlimit::Resource;
use gvnix_test::util::TestScenario;
use gvnix_test::{at_and_ucmd, new_ucmd, util_name};
use std::os::unix::ffi::OsStringExt;

#[test]
fn test_invalid_arg() {
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}

#[test]
fn test_with_tab() {
    new_ucmd!()
        .arg("with-tab.txt")
        .succeeds()
        .stdout_contains("        ")
        .stdout_does_not_contain("\t");
}

#[test]
fn test_with_trailing_tab() {
    new_ucmd!()
        .arg("with-trailing-tab.txt")
        .succeeds()
        .stdout_contains("with tabs=>  ")
        .stdout_does_not_contain("\t");
}

#[test]
fn test_with_trailing_tab_i() {
    new_ucmd!()
        .arg("with-trailing-tab.txt")
        .arg("-i")
        .succeeds()
        .stdout_contains("        // with tabs=>\t");
}

#[test]
fn test_with_tab_size() {
    new_ucmd!()
        .arg("with-tab.txt")
        .arg("--tabs=10")
        .succeeds()
        .stdout_contains("          ");
}

#[test]
fn test_with_space() {
    new_ucmd!()
        .arg("with-spaces.txt")
        .succeeds()
        .stdout_contains("    return");
}

#[test]
fn test_with_multiple_files() {
    new_ucmd!()
        .arg("with-spaces.txt")
        .arg("with-tab.txt")
        .succeeds()
        .stdout_contains("    return")
        .stdout_contains("        ");
}

#[test]
fn test_tabs() {
    // A blank separates stops as a comma does: `parse_tab_stops` takes the separator set
    // from `isblank()`, and in the C locale that is SP and HT (expand-common.c).
    for list in ["3 6 9", "3,6,9", "3\t6\t9", ", \t3,\t6 9,"] {
        new_ucmd!()
            .arg("--tabs")
            .arg(list)
            .pipe_in("a\tb\tc\td\te")
            .succeeds()
            .stdout_is("a  b  c  d e");
    }
}

#[test]
fn test_multiple_tabs_args() {
    // Not an override: `parse_tab_stops` appends to the one `tab` list of the run, so
    // three `-t` arguments give the list 3,6,9 (see UPSTREAM.md "Notes on the port").
    new_ucmd!()
        .args(&["--tabs=3", "--tabs=6", "--tabs=9"])
        .pipe_in("a\tb\tc\td\te")
        .succeeds()
        .stdout_is("a  b  c  d e");
}

#[test]
fn test_tabs_empty_string() {
    new_ucmd!()
        .args(&["--tabs", ""])
        .pipe_in("a\tb\tc")
        .succeeds()
        .stdout_is("a       b       c");
}

#[test]
fn test_tabs_comma_only() {
    new_ucmd!()
        .args(&["--tabs", ","])
        .pipe_in("a\tb\tc")
        .succeeds()
        .stdout_is("a       b       c");
}

#[test]
fn test_tabs_space_only() {
    new_ucmd!()
        .args(&["--tabs", " "])
        .pipe_in("a\tb\tc")
        .succeeds()
        .stdout_is("a       b       c");
}

#[test]
fn test_tabs_slash() {
    new_ucmd!()
        .args(&["--tabs", "/"])
        .pipe_in("a\tb\tc")
        .succeeds()
        .stdout_is("a       b       c");
}

#[test]
fn test_tabs_plus() {
    new_ucmd!()
        .args(&["--tabs", "+"])
        .pipe_in("a\tb\tc")
        .succeeds()
        .stdout_is("a       b       c");
}

#[test]
fn test_tabs_trailing_slash() {
    new_ucmd!()
        .arg("--tabs=1,/5")
        .pipe_in("\ta\tb\tc")
        .succeeds()
        //          0         1
        //          01234567890
        .stdout_is(" a   b    c");
}

#[test]
fn test_tabs_trailing_slash_long_columns() {
    new_ucmd!()
        .arg("--tabs=1,/3")
        .pipe_in("\taaaa\tbbbb\tcccc")
        .succeeds()
        //          0         1
        //          01234567890123456
        .stdout_is(" aaaa bbbb  cccc");
}

#[test]
fn test_tabs_trailing_plus() {
    new_ucmd!()
        .arg("--tabs=1,+5")
        .pipe_in("\ta\tb\tc")
        .succeeds()
        //          0         1
        //          012345678901
        .stdout_is(" a    b    c");
}

#[test]
fn test_tabs_trailing_plus_long_columns() {
    new_ucmd!()
        .arg("--tabs=1,+3")
        .pipe_in("\taaaa\tbbbb\tcccc")
        .succeeds()
        //          0         1
        //          012345678901234567
        .stdout_is(" aaaa  bbbb  cccc");
}

#[test]
fn test_tabs_must_be_ascending() {
    new_ucmd!()
        .arg("--tabs=1,1")
        .fails_with_code(1)
        .stderr_is("expand: tab sizes must be ascending\n");
}

#[test]
fn test_tabs_cannot_be_zero() {
    new_ucmd!()
        .arg("--tabs=0")
        .fails_with_code(1)
        .stderr_is("expand: tab size cannot be 0\n");
}

#[test]
fn test_tabs_keep_last_trailing_specifier() {
    // If there are multiple trailing specifiers, use only the last one
    // before the number.
    new_ucmd!()
        .arg("--tabs=1,+/+/5")
        .pipe_in("\ta\tb\tc")
        .succeeds()
        //          0         1
        //          01234567890
        .stdout_is(" a   b    c");
}

#[test]
fn test_tabs_comma_separated_no_numbers() {
    // Four specifiers and no stop: the list stays empty, so the default distance of 8
    // survives (`finalize_tab_stops` takes the specifier only when there is no explicit
    // stop; with `+,/,+,/` the last `set_*_size` won and `/` is `mutually exclusive` only
    // against a `+` that is still set at the end of the list).
    new_ucmd!()
        .arg("--tabs=+,/,+,/")
        .pipe_in("\ta\tb\tc")
        .succeeds()
        .stdout_is("        a       b       c");
}

#[test]
fn test_tabs_with_specifier_not_at_start() {
    // The reference's `quotearg` in the C.UTF-8 locale the harness pins (see the file
    // header): upstream spells the same message with uucore's `'…'` shell-escape.
    fn run_cmd(arg: &str, prefix: &str, suffix: &str) {
        // The specifier is part of the message's own text and GNU spells it with ASCII
        // apostrophes ("_('/' specifier not at start of number: %s')"); only the %s value
        // goes through quotearg, so only it comes out ‘…’ in this locale.
        let expected = format!(
            "expand: '{prefix}' specifier not at start of number: \u{2018}{suffix}\u{2019}\n"
        );
        new_ucmd!().arg(arg).fails_with_code(1).stderr_is(&expected);
    }
    run_cmd("--tabs=1/", "/", "/");
    run_cmd("--tabs=1/2", "/", "/2");
    run_cmd("--tabs=1+", "+", "+");
    run_cmd("--tabs=1+2", "+", "+2");
}

#[test]
fn test_tabs_with_specifier_only_allowed_with_last_value() {
    fn run_cmd(arg: &str, specifier: &str) {
        let expected =
            format!("expand: '{specifier}' specifier only allowed with the last value\n");
        new_ucmd!().arg(arg).fails_with_code(1).stderr_is(&expected);
    }
    run_cmd("--tabs=/1,2,3", "/");
    run_cmd("--tabs=1,/2,3", "/");
    new_ucmd!().arg("--tabs=1,2,/3").succeeds();

    run_cmd("--tabs=+1,2,3", "+");
    run_cmd("--tabs=1,+2,3", "+");
    new_ucmd!().arg("--tabs=1,2,+3").succeeds();
}

#[test]
fn test_tabs_with_invalid_chars() {
    // The quote runs from the first invalid byte to the end of the value, which is why
    // `1x2` names `x2` and not `1x2` (measured with the pinned binary).
    new_ucmd!()
        .arg("--tabs=x")
        .fails_with_code(1)
        .stderr_is("expand: tab size contains invalid character(s): \u{2018}x\u{2019}\n");
    new_ucmd!()
        .arg("--tabs=1x2")
        .fails_with_code(1)
        .stderr_is("expand: tab size contains invalid character(s): \u{2018}x2\u{2019}\n");
}

#[test]
fn test_tabs_with_too_large_size() {
    let arg = format!("--tabs={}", u128::MAX);
    let expected = format!(
        "expand: tab stop is too large \u{2018}{}\u{2019}\n",
        u128::MAX
    );
    new_ucmd!().arg(arg).fails_with_code(1).stderr_is(expected);
}

#[cfg(all(target_os = "linux", target_pointer_width = "64"))]
#[test]
fn test_large_tab_stop_without_tabs_does_not_allocate() {
    const AS_LIMIT: u64 = 200 * 1024 * 1024;

    new_ucmd!()
        .limit(Resource::AS, AS_LIMIT, AS_LIMIT)
        .arg("--tabs=267672676527678256")
        .pipe_in("hello\n")
        .succeeds()
        .stdout_is("hello\n");
}

#[test]
fn test_tabs_shortcut() {
    new_ucmd!()
        .args(&["-2", "-5", "-7"])
        .pipe_in("\ta\tb\tc")
        .succeeds()
        //          01234567890
        .stdout_is("  a  b c");
}

#[test]
fn test_comma_separated_tabs_shortcut() {
    new_ucmd!()
        .args(&["-2,5", "-7"])
        .pipe_in("\ta\tb\tc")
        .succeeds()
        //          01234567890
        .stdout_is("  a  b c");
}

#[test]
fn test_tabs_and_tabs_shortcut_mixed() {
    new_ucmd!()
        .args(&["-2", "--tabs=5", "-7"])
        .pipe_in("\ta\tb\tc")
        .succeeds()
        //          01234567890
        .stdout_is("  a  b c");
}

#[test]
fn test_ignore_initial_plus() {
    new_ucmd!()
        .args(&["--tabs=+3"])
        .pipe_in("\ta\tb\tc")
        .succeeds()
        //          01234567890
        .stdout_is("   a  b  c");
}

#[test]
fn test_ignore_initial_pluses() {
    new_ucmd!()
        .args(&["--tabs=++3"])
        .pipe_in("\ta\tb\tc")
        .succeeds()
        .stdout_is("   a  b  c");
}

#[test]
fn test_ignore_initial_slash() {
    new_ucmd!()
        .args(&["--tabs=/3"])
        .pipe_in("\ta\tb\tc")
        .succeeds()
        .stdout_is("   a  b  c");
}

#[test]
fn test_ignore_initial_slashes() {
    new_ucmd!()
        .args(&["--tabs=//3"])
        .pipe_in("\ta\tb\tc")
        .succeeds()
        .stdout_is("   a  b  c");
}

#[test]
fn test_ignore_initial_plus_slash_combination() {
    new_ucmd!()
        .args(&["--tabs=+/3"])
        .pipe_in("\ta\tb\tc")
        .succeeds()
        .stdout_is("   a  b  c");
}

#[test]
fn test_comma_with_plus_1() {
    new_ucmd!()
        .args(&["--tabs=3,+6"])
        .pipe_in("\t111\t222\t333")
        .succeeds()
        .stdout_is("   111   222   333");
}

#[test]
fn test_comma_with_plus_2() {
    new_ucmd!()
        .args(&["--tabs=1,+5"])
        .pipe_in("\ta\tb\tc")
        .succeeds()
        .stdout_is(" a    b    c");
}

#[test]
fn test_comma_with_plus_3() {
    new_ucmd!()
        .args(&["--tabs=2,+5"])
        .pipe_in("a\tb\tc")
        .succeeds()
        .stdout_is("a b    c");
}

#[test]
fn test_comma_with_plus_4() {
    new_ucmd!()
        .args(&["--tabs=1,3,+5"])
        .pipe_in("a\tb\tc")
        .succeeds()
        .stdout_is("a  b    c");
}

#[test]
fn test_args_override() {
    // Upstream's name is about its clap `args_override_self(true)`; what the case
    // actually pins is `-i` given twice, which the reference's option loop simply applies
    // twice (`convert_entire_line = false`). The `-t`-twice case is `test_multiple_tabs_args`.
    new_ucmd!()
        .args(&["-i", "-i", "with-trailing-tab.txt"])
        .succeeds()
        .stdout_is(
            "// !note: file contains significant whitespace
// * indentation uses <TAB> characters
int main() {
        // * next line has both a leading & trailing tab
        // with tabs=>\t
        return 0;
}
",
        );
}

#[test]
fn test_expand_directory() {
    new_ucmd!()
        .args(&["."])
        .fails_with_code(1)
        .stderr_contains("expand: .: Is a directory");
}

#[test]
fn test_nonexisting_file() {
    new_ucmd!()
        .args(&["nonexistent", "with-spaces.txt"])
        .fails_with_code(1)
        .stderr_contains("expand: nonexistent: No such file or directory")
        .stdout_contains_line("// !note: file contains significant whitespace");
}

#[test]
#[cfg(all(target_os = "linux", not(target_env = "musl")))]
fn test_read_error() {
    new_ucmd!()
        .arg("/proc/self/mem")
        .fails_with_code(1)
        .stderr_contains("expand: /proc/self/mem: Input/output error");
}

#[test]
#[cfg(target_os = "linux")]
fn test_expand_non_utf8_paths() {
    let (at, mut ucmd) = at_and_ucmd!();

    let filename = std::ffi::OsString::from_vec(vec![0xFF, 0xFE]);
    std::fs::write(at.plus(&filename), b"hello\tworld\ntest\tline\n").unwrap();

    ucmd.arg(&filename)
        .succeeds()
        .stdout_is("hello   world\ntest    line\n");
}

#[test]
fn test_wide_multibyte_char_width() {
    // PORTED AGAINST THE REFERENCE, not against upstream. Upstream measures a character
    // with `unicode_width` (display width); GNU 9.4's `expand.c` counts BYTES, so a tab
    // after 中 (3 bytes, width 2) is padded to column 8 from column 3 — 5 spaces, not 6 —
    // and after 😀 (4 bytes, width 2) from column 4 — 4 spaces. Measured with the pinned
    // binary (`printf '\xe4\xb8\xad\t|' | expand`); card §7.1.
    new_ucmd!()
        .pipe_in("\u{4E2D}\t|".as_bytes())
        .succeeds()
        .stdout_is("\u{4E2D}     |");
    new_ucmd!()
        .pipe_in("\u{1F600}\t|".as_bytes())
        .succeeds()
        .stdout_is("\u{1F600}    |");
}

#[test]
fn test_buffered_reads_new_line_no_tabs_in_first_chunk() {
    // test includes tabs after 1 full chunk of no tabs with new line
    // checks that the tabstop calculation is done to correct column.
    // The reference's own output is byte-identical to this fixture (measured:
    // `cargo xtask gnu-run expand -- applets/expand/tests/fixtures/expand/new_line_in_chunk.txt`),
    // so the fixture is used as upstream wrote it, whatever chunk size the reader has.
    new_ucmd!()
        .args(&["new_line_in_chunk.txt"])
        .succeeds()
        .stdout_is_fixture("new_line_in_chunk_expected.txt");
}

/// Not upstream: the same tab-list rows as the G5 matrix, run through the fixtures so a
/// ported-test run covers the obsolete form against this applet's own indented text too.
#[test]
fn test_tabs_shortcut_on_indented_file() {
    let ts = TestScenario::new(util_name!());
    ts.ucmd()
        .args(&["-t", "2,5", "with-tab.txt"])
        .succeeds()
        .stdout_is(
            "// !note: file contains significant whitespace\n\
             // * indentation uses <TAB> characters\n\
             int main() {\n  // with tabs\n  return 0;\n}\n",
        );
}
