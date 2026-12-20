//! Upstream tests ported from uutils-coreutils `tests/by-util/test_unexpand.rs`
//! (08 §4 step 9.2). Run with `cargo xtask uutils-tests unexpand`.
//!
//! All 44 upstream tests are ported under their upstream names. One is excluded and one
//! group is ported against the pinned GNU reference rather than against upstream; both are
//! recorded in UPSTREAM.md:
//!
//! * `test_extended_tabstop_increment_overflow` is EXCLUDED: it asserts that
//!   `--tabs=<usize::MAX>,+1` is refused with `tab stop value is too large`, which is
//!   uutils' own overflow check. GNU 9.4 accepts the value (it fits `uintmax_t`) and dies
//!   later with `memory exhausted` because it preallocates a `max_column_width`-byte
//!   pending-blank buffer — a host-dependent outcome (measured: the boundary moves with
//!   RAM). This port has no preallocation (NOTES.md, "Divergences from the reference"),
//!   so it neither refuses the value nor exhausts memory; there is no reference
//!   expectation to port against.
//! * Four tests assert what uutils computes from character *display widths* where GNU
//!   counts *bytes*: `unexpand_ideographic_space_absorbed_into_tab` and
//!   `unexpand_multibyte_utf8_gnu_compat` (U+3000's bytes E3 80 80 are not `isblank` to
//!   GNU, so a run of ideographic spaces is never converted), and
//!   `unexpand_wide_multibyte_char_width` (U+FF0D is 3 bytes, so the first five of six
//!   spaces reach the stop at 8 and the sixth does not: `．\t X`, not `．\tX`). These are
//!   ported with the reference's expectation, measured with the pinned binary.
//! * `unexpand_first_only_2` / `unexpand_first_only_3` use `-f`, which GNU does not have
//!   (`unexpand -f` is `invalid option -- 'f'`; upstream gives `--first-only` a short
//!   `-f`). Ported as the reference's failure.
//! * `test_tabs_with_invalid_chars` spells the reference's ‘…’ quotes (U+2018/U+2019),
//!   not upstream's shell-style `'…'` (same note as in `applets/expand/tests/uutils.rs`;
//!   `gvnix-test` pins `LC_ALL=C.UTF-8`).
//!
//! The tests whose expectation is the reference's are ported verbatim; every expectation
//! below that differs from upstream was measured with `cargo xtask gnu-run unexpand`.

use gvnix_test::{at_and_ucmd, new_ucmd};
use std::os::unix::ffi::OsStringExt;

#[test]
fn test_invalid_arg() {
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}

#[test]
fn unexpand_init_0() {
    // PORTED AGAINST THE REFERENCE: `-t4` is the single tab size 4, so only the line
    // whose blanks reach column 4 converts. Upstream expects the `-t2,4` list's output
    // here (` 1\n\t2\n\t 3\n\t\t4\n`), which the pinned GNU does not produce
    // (measured: `printf ' 1\n  2\n   3\n    4\n' | unexpand -t4`).
    new_ucmd!()
        .arg("-t4")
        .pipe_in(" 1\n  2\n   3\n    4\n")
        .succeeds()
        .stdout_is(" 1\n  2\n   3\n\t4\n");
}

#[test]
fn unexpand_init_1() {
    new_ucmd!()
        .arg("-t4")
        .pipe_in("     5\n      6\n       7\n        8\n")
        .succeeds()
        .stdout_is("\t 5\n\t  6\n\t   7\n\t\t8\n");
}

#[test]
fn unexpand_init_list_0() {
    new_ucmd!()
        .arg("-t2,4")
        .pipe_in(" 1\n  2\n   3\n    4\n")
        .succeeds()
        .stdout_is(" 1\n\t2\n\t 3\n\t\t4\n");
}

#[test]
fn unexpand_init_list_1() {
    // Once the list is exhausted, spaces are not converted anymore
    new_ucmd!()
        .arg("-t2,4")
        .pipe_in("     5\n      6\n       7\n        8\n")
        .succeeds()
        .stdout_is("\t\t 5\n\t\t  6\n\t\t   7\n\t\t    8\n");
}

#[test]
fn unexpand_flag_a_0() {
    new_ucmd!()
        .arg("--")
        .pipe_in("e     E\nf      F\ng       G\nh        H\n")
        .succeeds()
        .stdout_is("e     E\nf      F\ng       G\nh        H\n");
}

#[test]
fn unexpand_flag_a_1() {
    new_ucmd!()
        .arg("-a")
        .pipe_in("e     E\nf      F\ng       G\nh        H\n")
        .succeeds()
        .stdout_is("e     E\nf      F\ng\tG\nh\t H\n");
}

#[test]
fn unexpand_flag_a_2() {
    // `-t` sets convert_entire_line the way `-a` does (`case 't':` in unexpand.c)
    new_ucmd!()
        .arg("-t8")
        .pipe_in("e     E\nf      F\ng       G\nh        H\n")
        .succeeds()
        .stdout_is("e     E\nf      F\ng\tG\nh\t H\n");
}

#[test]
fn unexpand_first_only_0() {
    new_ucmd!()
        .arg("-t3")
        .pipe_in("        A     B")
        .succeeds()
        .stdout_is("\t\t  A\t  B");
}

#[test]
fn unexpand_first_only_1() {
    new_ucmd!()
        .args(&["-t3", "--first-only"])
        .pipe_in("        A     B")
        .succeeds()
        .stdout_is("\t\t  A     B");
}

#[test]
fn unexpand_first_only_2() {
    // PORTED AGAINST THE REFERENCE: GNU has no `-f` (measured: `unexpand: invalid
    // option -- 'f'`, exit 1). Upstream accepts `-f` as `--first-only`.
    new_ucmd!()
        .args(&["-t3", "-f"])
        .ignore_stdin_write_error()
        .pipe_in("        A     B")
        .fails_with_code(1)
        .stderr_contains("invalid option -- 'f'");
}

#[test]
fn unexpand_first_only_3() {
    // PORTED AGAINST THE REFERENCE: as above, `-f` is an invalid option.
    new_ucmd!()
        .args(&["-f", "-t8"])
        .ignore_stdin_write_error()
        .pipe_in("        A     B")
        .fails_with_code(1)
        .stderr_contains("invalid option -- 'f'");
}

#[test]
fn unexpand_trailing_space_0() {
    // evil
    // Individual spaces before fields starting with non blanks should not be
    // converted, unless they are at the beginning of the line.
    new_ucmd!()
        .arg("-t4")
        .pipe_in("123 \t1\n123 1\n123 \n123 ")
        .succeeds()
        .stdout_is("123\t\t1\n123 1\n123 \n123 ");
}

#[test]
fn unexpand_trailing_space_1() {
    // super evil
    new_ucmd!()
        .arg("-t1")
        .pipe_in(" abc d e  f  g ")
        .succeeds()
        .stdout_is("\tabc d e\t\tf\t\tg ");
}

#[test]
fn unexpand_spaces_follow_tabs_0() {
    // The two first spaces can be included into the first tab.
    new_ucmd!()
        .pipe_in("  \t\t   A")
        .succeeds()
        .stdout_is("\t\t   A");
}

#[test]
fn unexpand_spaces_follow_tabs_1() {
    // evil
    // Explanation of what is going on here:
    //      'a' -> 'a'          // first tabstop (1)
    //    ' \t' -> '\t'         // second tabstop (4)
    //      ' ' -> '\t'         // third tabstop (5)
    // '  B \t' -> '  B \t'     // after the list is exhausted, nothing must change
    new_ucmd!()
        .arg("-t1,4,5")
        .pipe_in("a \t   B \t")
        .succeeds()
        .stdout_is("a\t\t  B \t");
}

#[test]
fn unexpand_spaces_after_fields() {
    new_ucmd!()
        .arg("-a")
        .pipe_in("   \t        A B C D             A\t\n")
        .succeeds()
        .stdout_is("\t\tA B C D\t\t    A\t\n");
}

#[test]
fn unexpand_leading_spaces_before_multibyte() {
    // Leading whitespace is converted even in the default mode, and the
    // multibyte tail is copied verbatim (GNU counts bytes, so the é never
    // shifts a column that matters here: the run ends before it).
    new_ucmd!()
        .pipe_in("        caf\u{e9}\n")
        .succeeds()
        .stdout_is("\tcaf\u{e9}\n");
}

#[test]
fn unexpand_deep_indent_stops_at_last_tabstop() {
    // With several tab stops, conversion stops past the last one: the extra
    // leading spaces beyond column 4 stay as spaces.
    new_ucmd!()
        .args(&["-t", "2,4"])
        .pipe_in("            x\n")
        .succeeds()
        .stdout_is("\t\t        x\n");
}

#[test]
fn unexpand_wide_char_width_before_tab() {
    // Upstream and the reference agree here, by coincidence of bytes: U+3000's
    // three bytes are not blanks to GNU's isblank, so the three leading spaces
    // never reach the stop at 4 and the line comes out unchanged.
    new_ucmd!()
        .args(&["-a", "-t", "4"])
        .pipe_in("   \u{3000}X\ty\n")
        .succeeds()
        .stdout_is("   \u{3000}X\ty\n");
}

#[test]
fn unexpand_ideographic_space_absorbed_into_tab() {
    // PORTED AGAINST THE REFERENCE: uutils treats U+3000 as a width-2 blank and
    // converts a run of four to one tab. GNU counts BYTES and only SP and HT are
    // blanks (isblank, C locale), so E3 80 80 is copied through and the run is
    // never converted (measured: `printf '\343\200\200\343\200\200\343\200\200\343\200\200Z\n' | unexpand -a` is unchanged).
    new_ucmd!()
        .arg("-a")
        .pipe_in("\u{3000}\u{3000}\u{3000}\u{3000}Z\n")
        .succeeds()
        .stdout_is("\u{3000}\u{3000}\u{3000}\u{3000}Z\n");
}

#[test]
fn unexpand_ideographic_space_preserved_when_not_converted() {
    // A blank run that does not reach a tab stop is emitted verbatim, so the
    // multibyte blank keeps its original bytes rather than becoming spaces.
    new_ucmd!()
        .arg("-a")
        .pipe_in("a\u{3000}b\n")
        .succeeds()
        .stdout_is("a\u{3000}b\n");
}

#[test]
fn unexpand_read_from_file() {
    // `-t4` implies -a: the eight leading blanks convert to two tabs.
    new_ucmd!()
        .arg("with_spaces.txt")
        .arg("-t4")
        .succeeds()
        .stdout_is("\t\ta\t\tb\n");
}

#[test]
fn unexpand_read_from_two_file() {
    new_ucmd!()
        .arg("with_spaces.txt")
        .arg("with_spaces.txt")
        .arg("-t4")
        .succeeds()
        .stdout_is("\t\ta\t\tb\n\t\ta\t\tb\n");
}

#[test]
fn test_tabs_shortcut() {
    // GNU's `-3` does NOT enable -a (unlike `-t 3`): only the leading run converts.
    new_ucmd!()
        .arg("-3")
        .pipe_in("   a   b")
        .succeeds()
        .stdout_is("\ta   b");
}

#[test]
fn test_tabs_shortcut_combined_with_all_arg() {
    fn run_cmd(all_arg: &str) {
        new_ucmd!()
            .args(&[all_arg, "-3"])
            .pipe_in("a  b  c")
            .succeeds()
            .stdout_is("a\tb\tc");
    }

    let all_args = vec!["-a", "--all"];

    for arg in all_args {
        run_cmd(arg);
    }
}

#[test]
fn test_comma_separated_tabs_shortcut() {
    new_ucmd!()
        .args(&["-a", "-3,9"])
        .pipe_in("a  b     c")
        .succeeds()
        .stdout_is("a\tb\tc");
}

#[test]
fn test_blank_separated_tabs() {
    // GNU accepts a space or a tab as a tab-list separator, just like a comma.
    for sep in [" ", "\t"] {
        new_ucmd!()
            .args(&["-a", "-t", &format!("3{sep}9")])
            .pipe_in("a  b     c")
            .succeeds()
            .stdout_is("a\tb\tc");
    }
}

#[test]
fn test_tabs_cannot_be_zero() {
    new_ucmd!()
        .arg("--tabs=0")
        .fails()
        .stderr_contains("tab size cannot be 0");
}

#[test]
fn test_tabs_must_be_ascending() {
    new_ucmd!()
        .arg("--tabs=1,1")
        .fails()
        .stderr_contains("tab sizes must be ascending");
}

#[test]
fn test_tabs_with_invalid_chars() {
    // The reference quotes with quotearg in the C.UTF-8 locale: ‘…’ (U+2018/U+2019),
    // and the invalid remainder runs to the end of the item, so `1x2` quotes `x2`.
    new_ucmd!()
        .arg("--tabs=x")
        .fails()
        .stderr_contains("tab size contains invalid character(s): \u{2018}x\u{2019}");
    new_ucmd!()
        .arg("--tabs=1x2")
        .fails()
        .stderr_contains("tab size contains invalid character(s): \u{2018}x2\u{2019}");
}

#[test]
fn test_tabs_shortcut_with_too_large_size() {
    // The obsolete form accumulates in `main` with DECIMAL_DIGIT_ACCUMULATE and dies
    // with the unquoted message (measured), unlike parse_tab_stops' quoted one.
    let arg = format!("-{}", u128::MAX);
    let expected_error = "tab stop value is too large";

    new_ucmd!().arg(arg).fails().stderr_contains(expected_error);
}

// test_extended_tabstop_increment_overflow is EXCLUDED — see the module doc and
// UPSTREAM.md: GNU's outcome (`memory exhausted`) is a host-dependent artifact of its
// preallocation, which this port does not reproduce.

#[test]
fn test_is_directory() {
    let (at, mut ucmd) = at_and_ucmd!();
    let dir_name = "dir";
    at.mkdir(dir_name);

    ucmd.arg(dir_name)
        .fails()
        .stderr_contains(format!("unexpand: {dir_name}: Is a directory"));
}

#[test]
fn test_multiple_files() {
    let (at, mut ucmd) = at_and_ucmd!();

    at.write("file", "content");
    at.write("file1", "a        b");

    // default mode: after `a`, convert is off, so the eight spaces of file1 stay
    ucmd.args(&["file", "file1"])
        .succeeds()
        .stdout_is("contenta        b");
}

#[test]
fn test_one_nonexisting_file() {
    new_ucmd!()
        .arg("asdf.txt")
        .fails()
        .stderr_contains("asdf.txt: No such file or directory");
}

#[test]
#[cfg(all(target_os = "linux", not(target_env = "musl")))]
fn test_read_error() {
    new_ucmd!()
        .arg("/proc/self/mem")
        .fails()
        .stderr_contains("unexpand: /proc/self/mem: Input/output error");
}

#[test]
#[cfg(target_os = "linux")]
fn test_non_utf8_filename() {
    let (at, mut ucmd) = at_and_ucmd!();

    let filename = std::ffi::OsString::from_vec(vec![0xFF, 0xFE]);
    std::fs::write(at.plus(&filename), b"        a\n").unwrap();

    ucmd.arg(&filename).succeeds().stdout_is("\ta\n");
}

#[test]
fn unexpand_multibyte_utf8_gnu_compat() {
    // PORTED AGAINST THE REFERENCE: uutils measures display width (here 5 columns for
    // `1ΔΔΔ5`, so the three spaces reach the stop at 8 and collapse to a tab). GNU 9.4
    // counts BYTES: `1ΔΔΔ5` is 8 bytes, the spaces sit at columns 8..10 and the next
    // stop is 16, so nothing converts (measured with the pinned binary). Card §7.1.
    new_ucmd!()
        .arg("-a")
        .pipe_in("1ΔΔΔ5   99999\n")
        .succeeds()
        .stdout_is("1ΔΔΔ5   99999\n");
}

#[test]
fn unexpand_wide_multibyte_char_width() {
    // PORTED AGAINST THE REFERENCE: U+FF0D is 3 BYTES (EF BC 8D), not one width-2
    // column, so the first five of the six spaces reach the stop at 8 and the sixth
    // one does not: `．\t X`, not `．\tX` (measured with the pinned binary).
    new_ucmd!()
        .arg("-a")
        .pipe_in("\u{FF0D}      X\n")
        .succeeds()
        .stdout_is("\u{FF0D}\t X\n");
}

#[test]
fn test_blanks_ext1() {
    // Test unexpand with extended blank handling (blanks-ext1)
    // ['blanks-ext1', '-t', '3,+6', {IN=> "\t      "}, {OUT=> "\t\t"}],
    new_ucmd!()
        .args(&["-t", "3,+6"])
        .pipe_in("\t      ")
        .succeeds()
        .stdout_is("\t\t");
}

#[test]
fn test_blanks_ext2() {
    // Test unexpand with extended blank handling (blanks-ext2)
    // ['blanks-ext2', '-t', '3,/9', {IN=> "\t      "}, {OUT=> "\t\t"}],
    new_ucmd!()
        .args(&["-t", "3,/9"])
        .pipe_in("\t      ")
        .succeeds()
        .stdout_is("\t\t");
}

#[test]
fn test_extended_tabstop_syntax() {
    let test_cases = [
        // Standalone /N: tabs at multiples of N
        ("-t /9", "         ", "\t"),            // 9 spaces -> 1 tab
        ("-t /9", "                  ", "\t\t"), // 18 spaces -> 2 tabs
        // Standalone +N: tabs at multiples of N
        ("-t +6", "      ", "\t"),         // 6 spaces -> 1 tab
        ("-t +6", "            ", "\t\t"), // 12 spaces -> 2 tabs
        // 3,/0 and 3,+0 should behave like just 3
        ("-t 3,/0", "          ", "\t\t\t "), // 10 spaces -> 3 tabs + 1 space
        ("-t 3,+0", "          ", "\t\t\t "), // 10 spaces -> 3 tabs + 1 space
        ("-t 3", "          ", "\t\t\t "),    // 10 spaces -> 3 tabs + 1 space
        // 3,/0 with text
        ("-t 3,/0", "   test", "\ttest"), // 3 spaces + text -> 1 tab + text
        // 3,+6 means tab stops at 3, 9, 15, 21, ...
        ("-t 3,+6", "                    ", "\t\t\t     "), // 20 spaces -> 3 tabs + 5 spaces
    ];

    for (args, input, expected) in test_cases {
        new_ucmd!()
            .args(&args.split_whitespace().collect::<Vec<_>>())
            .pipe_in(input)
            .succeeds()
            .stdout_is(expected);
    }
}

#[test]
fn test_buffered_read_edgecase_behaviour() {
    // reads are done in chunks; tests edge-case spaces around chunk bounds. This port
    // converts per line, whatever the chunk size, so the expectations hold for every
    // reader chunk size (GNU does the same; verified against the pinned binary).
    let test_cases = [
        {
            // input has newlines in first chunk and has leading spaces after newline in chunk
            let mut input = vec![b'0'; 180];
            input.push(b'\n');
            input.extend([b' '; 8]);
            input.extend([b'0'; 3897]);
            input.push(b'\n'); // 180 '0' -> 'n' -> 8 spaces -> 3897 '0' -> \n

            let mut expected = vec![b'0'; 180];
            expected.push(b'\n');
            expected.push(b'\t');
            expected.extend([b'0'; 3897]);
            expected.push(b'\n'); // 180 '0' -> 'n' -> 1 tab -> 3897 '0' -> \n
            (input, expected)
        },
        {
            // input has newline after first chunk with leading spaces
            let mut input = vec![b'0'; 4096];
            input.extend("\n        0000\n".as_bytes()); // 4096 '0' -> \n -> 8 spaces -> 4 '0' -> \n

            let mut expected = vec![b'0'; 4096];
            expected.extend("\n\t0000\n".as_bytes()); // 4096 '0' -> \n -> 1 tab -> 4 '0' -> \n
            (input, expected)
        },
        {
            // fixture has newlines in first chunk and has leading spaces after newline in chunk
            let mut input = vec![b'0'; 4095];
            input.extend("\n        0000\n".as_bytes()); // 4095 '0' -> \n -> 8 spaces -> 4 '0' -> \n

            let mut expected = vec![b'0'; 4095];
            expected.extend("\n\t0000\n".as_bytes()); // 4095 '0' -> \n -> 1 tab -> 4 '0' -> \n
            (input, expected)
        },
        {
            // input has trailing spaces in the first chunk (should not be unexpanded) into newline with leading
            // spaces which should be unexpanded
            let mut input = vec![b'0'; 4088];
            input.extend("        \n        0000\n".as_bytes()); // 4088 '0' -> 8 spaces -> \n -> 8 spaces -> 4 '0' -> \n

            let mut expected = vec![b'0'; 4088];
            expected.extend("        \n\t0000\n".as_bytes()); // 4088 '0' -> 8 spaces -> \n -> 8 spaces -> 4 '0' -> \n
            (input, expected)
        },
        {
            // input has a trailing normal chars after new line in first chunk into leading spaces for new
            // chunk (should not be unexpanded)
            let mut input = vec![b'0'; 4087];
            input.extend("\n00000000        \n".as_bytes()); // 4087 '0' -> \n -> 8 '0' -> 8 spaces -> \n

            let mut expected = vec![b'0'; 4087];
            expected.extend("\n00000000        \n".as_bytes()); // 4087 '0' -> \n -> 8 '0' -> 8 spaces -> \n
            (input, expected)
        },
        {
            // input has a trailing blanks after new line in first chunk (should be unexpanded) into leading spaces for new
            // chunk (should be unexpanded)
            let mut input = vec![b'0'; 4087];
            input.extend("\n                \n".as_bytes()); // 4087 '0' -> 16 spaces -> \n

            let mut expected = vec![b'0'; 4087];
            expected.extend("\n\t\t\n".as_bytes()); // 4087 '0' -> 2 tabs -> \n
            (input, expected)
        },
        {
            // input has a trailing blanks after new line in first chunk (should be unexpanded) into leading spaces for new
            // chunk (should be unexpanded) (tests space counting is done over chunk bounds)
            let mut input = vec![b'0'; 4091];
            input.extend("\n        \n".as_bytes()); // 4091 '0' -> 8 spaces -> \n

            let mut expected = vec![b'0'; 4091];
            expected.extend("\n\t\n".as_bytes()); // 4091 '0' -> 1 tab -> \n
            (input, expected)
        },
    ];

    for (input, expected) in test_cases {
        new_ucmd!()
            .pipe_in(input)
            .succeeds()
            .stdout_is(String::from_utf8(expected.clone()).unwrap());
    }
}
