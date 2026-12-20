//! Upstream tests ported from uutils-coreutils `tests/by-util/test_fmt.rs` (08 §4 step
//! 9.2). Run with `cargo xtask uutils-tests fmt`.
//!
//! Every test of an in-scope flag is ported under its upstream name. Not ported (all
//! listed under "Excluded upstream tests" in UPSTREAM.md): `test_fmt_quick` (`-q`/
//! `--quick` does not exist in GNU coreutils 9.4), and the seven `prefix_*` /
//! `*_skip_prefix_*` tests, which exercise options GNU 9.4 does not have (`-P`, `-x`,
//! `-X`, `--skip-prefix`, `--exact-prefix`, `--exact-skip-prefix`) or fixtures that
//! encode uutils' skip-prefix semantics rather than the reference's.
//!
//! Where upstream's *expectation* is what uutils does rather than what the pinned GNU
//! does — display widths instead of bytes, uutils' own error wording, uutils' goal
//! algorithm — the test is ported with the expectation measured from the reference
//! binary, and the reason is in the comment above it and in UPSTREAM.md. GNU 9.4 quotes
//! refused width/goal values with the locale's quotes (`\u{2018}…\u{2019}` here, as the
//! reference prints them), which uutils spells as ASCII `'…'`.

#[cfg(target_os = "linux")]
use gvnix_test::at_and_ucmd;
use gvnix_test::new_ucmd;

/// What GNU 9.4 prints when a width or goal value is refused: `fmt: invalid width:
/// 'VALUE'`, with the value quoted in the locale's quotes and, for a number out of
/// `xdectoint`'s range, the errno text appended.
fn width_error(value: &str, errno_text: &str) -> String {
    format!("fmt: invalid width: \u{2018}{value}\u{2019}{errno_text}\n")
}

#[test]
fn test_invalid_arg() {
    // GNU: `fmt: unrecognized option '--definitely-invalid'` plus the Try line, exit 1.
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}

#[test]
fn test_invalid_input() {
    // A directory: `fopen` succeeds, the first read fails, and GNU reports a bare
    // `fmt: read error` (the format string has no `%s`), exit 1.
    new_ucmd!().arg(".").fails_with_code(1);
}

#[test]
fn test_fmt() {
    // The whole fixture is one paragraph, so the default reflow joins it to one line.
    new_ucmd!()
        .arg("one-word-per-line.txt")
        .succeeds()
        .stdout_is("this is a file with one word per line\n");
}

#[test]
fn test_fmt_width() {
    for param in ["-w", "--width"] {
        new_ucmd!()
            .args(&["one-word-per-line.txt", param, "10"])
            .succeeds()
            .stdout_is("this is a\nfile with\none word\nper line\n");
    }
    // The last width wins, as in GNU (the earlier `-w50` is overwritten by `--width 10`).
    new_ucmd!()
        .args(&["one-word-per-line.txt", "-w50", "--width", "10"])
        .succeeds()
        .stdout_is("this is a\nfile with\none word\nper line\n");
}

#[test]
fn test_fmt_width_max_display_width() {
    // uutils measures display columns here; GNU 9.4 counts bytes and its optimal
    // line-breaking splits `aa bb cc dd ee` at width 8 as measured from the reference
    // (both widths give the same output — at width 7 `aa bb` would be 5 bytes, under
    // the goal, and the optimal cost prefers the break after `aa`).
    let input = "aa bb cc dd ee";
    let expected = "aa\nbb cc\ndd ee\n";
    new_ucmd!()
        .args(&["-w", "8"])
        .pipe_in(input)
        .succeeds()
        .stdout_is(expected);
    new_ucmd!()
        .args(&["-w", "7"])
        .pipe_in(input)
        .succeeds()
        .stdout_is(expected);
}

/// Regression for https://github.com/uutils/coreutils/issues/10095
///
/// GNU `fmt` measures `-w` in UTF-8 bytes (not Unicode display columns). Measured
/// against the pinned GNU coreutils 9.4 — the expectation is the reference's.
#[test]
fn test_fmt_width_multibyte_gnu_compatible() {
    new_ucmd!()
        .args(&["-w", "10"])
        .pipe_in("漢 字 test 日 本 語")
        .succeeds()
        .stdout_is("漢 字\ntest 日\n本 語\n");

    new_ucmd!()
        .args(&["-w", "15"])
        .pipe_in("漢字 test 日本語")
        .succeeds()
        .stdout_is("漢字 test\n日本語\n");
}

#[test]
fn test_fmt_width_invalid() {
    // GNU spells the quotes with the locale's, not ASCII (measured); and an invalid
    // width can be successfully overwritten later, because the value is only checked
    // after the last option.
    new_ucmd!()
        .args(&["one-word-per-line.txt", "-w", "apple"])
        .fails_with_code(1)
        .no_stdout()
        .stderr_is(width_error("apple", ""));
    new_ucmd!()
        .args(&["one-word-per-line.txt", "-w", "apple", "-w10"])
        .succeeds()
        .stdout_is("this is a\nfile with\none word\nper line\n");
}

#[test]
fn test_fmt_positional_width() {
    new_ucmd!()
        .args(&["-10", "one-word-per-line.txt"])
        .succeeds()
        .stdout_is("this is a\nfile with\none word\nper line\n");
}

#[test]
fn test_small_width() {
    for width in ["0", "1", "2", "3"] {
        for param in ["-w", "--width"] {
            new_ucmd!()
                .args(&[param, width, "one-word-per-line.txt"])
                .succeeds()
                .stdout_is("this\nis\na\nfile\nwith\none\nword\nper\nline\n");
        }
    }
}

#[test]
fn test_fmt_width_too_big() {
    for param in ["-w", "--width"] {
        new_ucmd!()
            .args(&["one-word-per-line.txt", param, "2501"])
            .fails_with_code(1)
            .stderr_is(width_error("2501", ": Numerical result out of range"));
    }
    // However, as a temporary value it is okay: the last width is what counts.
    new_ucmd!()
        .args(&["one-word-per-line.txt", "-w2501", "--width", "10"])
        .succeeds()
        .stdout_is("this is a\nfile with\none word\nper line\n");
}

#[test]
fn test_fmt_invalid_width() {
    for param in ["-w", "--width"] {
        new_ucmd!()
            .args(&["one-word-per-line.txt", param, "invalid"])
            .fails_with_code(1)
            .stderr_contains("invalid width");
    }
}

#[test]
fn test_fmt_positional_width_not_first() {
    // GNU 9.4's own wording, measured: the digit is refused, with the Try line.
    new_ucmd!()
        .args(&["one-word-per-line.txt", "-10"])
        .fails_with_code(1)
        .stderr_contains(
            "fmt: invalid option -- 1; -WIDTH is recognized only when it is the first\noption; use -w N instead",
        );
}

#[test]
fn test_fmt_width_not_valid_number() {
    new_ucmd!()
        .args(&["-25x", "one-word-per-line.txt"])
        .fails_with_code(1)
        .stderr_is(width_error("25x", ""));
}

#[test]
fn test_fmt_goal() {
    // Upstream marks this `#[ignore]` ("our 'goal' algorithm is very different from
    // GNU"); the expectation below is what the pinned GNU measures, and uutils' own
    // expected text agrees with it.
    for param in ["-g", "--goal"] {
        new_ucmd!()
            .args(&["one-word-per-line.txt", param, "7"])
            .succeeds()
            .stdout_is("this is a\nfile with one\nword per line\n");
    }
    new_ucmd!()
        .args(&["one-word-per-line.txt", "-g40", "-g7"])
        .succeeds()
        .stdout_is("this is a\nfile with one\nword per line\n");
}

#[test]
fn test_fmt_goal_too_big() {
    // uutils expects its own wording (`fmt: GOAL cannot be greater than WIDTH.`); the
    // pinned GNU 9.4 refuses the goal as a width, with the errno text (measured).
    for param in ["-g", "--goal"] {
        new_ucmd!()
            .args(&["one-word-per-line.txt", "--width=75", param, "76"])
            .fails_with_code(1)
            .stderr_is(width_error("76", ": Numerical result out of range"));
    }
}

#[test]
fn test_fmt_goal_bigger_than_default_width_of_75() {
    for param in ["-g", "--goal"] {
        new_ucmd!()
            .args(&["one-word-per-line.txt", param, "76"])
            .fails_with_code(1)
            .stderr_is(width_error("76", ": Numerical result out of range"));
    }
}

#[test]
fn test_fmt_too_big_goal_sometimes_okay() {
    // Upstream `#[ignore]`s this and expects one line for both; the pinned GNU does not
    // (measured): with `--width=75` the goal 10 only bends the preference and the whole
    // paragraph stays on one line, but `-g76 -g10` alone resolves the width to the last
    // goal plus 10 (fmt.c's `max_width = goal_width + 10`), so it rewraps at 20.
    new_ucmd!()
        .args(&["one-word-per-line.txt", "--width=75", "-g76", "-g10"])
        .succeeds()
        .stdout_is("this is a file with one word per line\n");
    new_ucmd!()
        .args(&["one-word-per-line.txt", "-g76", "-g10"])
        .succeeds()
        .stdout_is("this is a\nfile with\none word per line\n");
}

#[test]
fn test_fmt_goal_too_small_to_check_negative_minlength() {
    for param in ["-g", "--goal"] {
        new_ucmd!()
            .args(&["one-word-per-line.txt", "--width=75", param, "10"])
            .succeeds()
            .stdout_is("this is a file with one word per line\n");
    }
}

#[test]
fn test_fmt_non_existent_file() {
    // The one message where uutils and GNU 9.4 agree exactly (including the ASCII
    // shell-escape quotes of `quoteaf`).
    new_ucmd!()
        .args(&["non-existing"])
        .fails_with_code(1)
        .stderr_is("fmt: cannot open 'non-existing' for reading: No such file or directory\n");
}

#[test]
fn test_fmt_invalid_goal() {
    // GNU complains about "invalid width" for a bad goal — uutils intentionally
    // deviates with a more helpful message; we match GNU (measured).
    for param in ["-g", "--goal"] {
        new_ucmd!()
            .args(&["one-word-per-line.txt", param, "invalid"])
            .fails_with_code(1)
            .stderr_is(width_error("invalid", ""));
    }
}

#[test]
fn test_fmt_invalid_goal_override() {
    new_ucmd!()
        .args(&["one-word-per-line.txt", "-g", "apple", "-g", "74"])
        .succeeds()
        .stdout_is("this is a file with one word per line\n");
}

#[test]
fn test_fmt_invalid_goal_width_priority() {
    // The width is validated first, whichever option came last (measured).
    new_ucmd!()
        .args(&["one-word-per-line.txt", "-g", "apple", "-w", "banana"])
        .fails_with_code(1)
        .no_stdout()
        .stderr_is(width_error("banana", ""));
    new_ucmd!()
        .args(&["one-word-per-line.txt", "-w", "banana", "-g", "apple"])
        .fails_with_code(1)
        .no_stdout()
        .stderr_is(width_error("banana", ""));
}

#[test]
fn test_fmt_set_goal_not_contain_width() {
    for param in ["-g", "--goal"] {
        new_ucmd!()
            .args(&["one-word-per-line.txt", param, "74"])
            .succeeds()
            .stdout_is("this is a file with one word per line\n");
    }
}

#[test]
fn split_does_not_reflow() {
    for arg in ["-s", "-ss", "--split-only"] {
        new_ucmd!()
            .arg("one-word-per-line.txt")
            .arg(arg)
            .succeeds()
            .stdout_is_fixture("one-word-per-line.txt");
    }
}

#[test]
fn prefix_ignores_leading_whitespace_without_exact_prefix() {
    // The `-P`/`--skip-prefix` half of uutils' prefix tests is not ported (GNU has no
    // such option); this one is plain GNU `-p` and the reference gives the same output
    // as uutils (measured).
    for prefix_args in [vec!["-p", "> "], vec!["--prefix", "> "]] {
        new_ucmd!()
            .args(&prefix_args)
            .pipe_in("  > alpha\n  > beta\n")
            .succeeds()
            .stdout_is("  > alpha beta\n");
    }
}

#[test]
fn test_fmt_unicode_whitespace_handling() {
    // Character classification: GNU fmt recognises only ASCII whitespace, so Unicode
    // space-like characters are ordinary bytes and do not split a line. Measured: the
    // input comes back as one line with its trailing newline added.
    let non_breaking_space = "\u{00A0}"; // U+00A0 NO-BREAK SPACE
    let figure_space = "\u{2007}"; // U+2007 FIGURE SPACE
    let narrow_no_break_space = "\u{202F}"; // U+202F NARROW NO-BREAK SPACE

    for (name, ch) in [
        ("non-breaking space", non_breaking_space),
        ("figure space", figure_space),
        ("narrow no-break space", narrow_no_break_space),
        ("word joiner", "\u{2060}"),
        ("cyrillic kha", "\u{0445}"),
    ] {
        let input = format!("={ch}=");
        let result = new_ucmd!()
            .args(&["-s", "-w1"])
            .pipe_in(input.as_bytes())
            .succeeds();

        assert_eq!(
            result.stdout_str().lines().count(),
            1,
            "Failed for {name}: Unicode character should not be treated as whitespace"
        );
    }
}

#[test]
fn test_fmt_knuth_plass_line_breaking() {
    // The upstream expectation was written against GNU-compatible behaviour and the
    // pinned GNU 9.4 measures byte-for-byte the same output (checked); GNU's cost model
    // and uutils' Knuth-Plass variant happen to agree on this paragraph.
    let input = "@command{fmt} prefers breaking lines at the end of a sentence, and tries to\n\
                avoid line breaks after the first word of a sentence or before the last word\n\
                of a sentence.  A @dfn{sentence break} is defined as either the end of a\n\
                paragraph or a word ending in any of @samp{.?!}, followed by two spaces or end\n\
                of line, ignoring any intervening parentheses or quotes.  Like @TeX{},\n\
                @command{fmt} reads entire ''paragraphs'' before choosing line breaks; the\n\
                algorithm is a variant of that given by\n\
                Donald E. Knuth and Michael F. Plass\n\
                in ''Breaking Paragraphs Into Lines'',\n\
                @cite{Software---Practice & Experience}\n\
                @b{11}, 11 (November 1981), 1119--1184.";

    let expected = "@command{fmt} prefers breaking lines at the end of a sentence,\n\
                   and tries to avoid line breaks after the first word of a sentence\n\
                   or before the last word of a sentence.  A @dfn{sentence break}\n\
                   is defined as either the end of a paragraph or a word ending\n\
                   in any of @samp{.?!}, followed by two spaces or end of line,\n\
                   ignoring any intervening parentheses or quotes.  Like @TeX{},\n\
                   @command{fmt} reads entire ''paragraphs'' before choosing line\n\
                   breaks; the algorithm is a variant of that given by Donald\n\
                   E. Knuth and Michael F. Plass in ''Breaking Paragraphs Into\n\
                   Lines'', @cite{Software---Practice & Experience} @b{11}, 11\n\
                   (November 1981), 1119--1184.\n";

    new_ucmd!()
        .args(&["-g", "60", "-w", "72"])
        .pipe_in(input)
        .succeeds()
        .stdout_is(expected);
}

#[test]
#[cfg(target_os = "linux")]
fn test_fmt_non_utf8_paths() {
    use std::os::unix::ffi::OsStringExt;

    let (at, mut ucmd) = at_and_ucmd!();
    let filename = std::ffi::OsString::from_vec(vec![0xFF, 0xFE]);

    std::fs::write(at.plus(&filename), b"hello world this is a test").unwrap();

    ucmd.arg(&filename).succeeds();
}

#[test]
fn fmt_reflow_unicode() {
    // uutils' expectation happens to equal the reference's here (measured): at width 4
    // in bytes, each token is longer than the width and goes on its own line.
    new_ucmd!()
        .args(&["-w", "4"])
        .pipe_in("漢字漢字 💐 日本語の文字\n")
        .succeeds()
        .stdout_is("漢字漢字\n💐\n日本語の文字\n");
}

#[test]
fn test_fmt_invalid_utf8() {
    // Regression test for handling invalid UTF-8 input (e.g. ISO-8859-1): the raw byte
    // passes through, not a lossy replacement (measured: `3d a0 3d 0a`).
    let input = b"=\xA0=";
    new_ucmd!()
        .args(&["-s", "-w1"])
        .pipe_in(input)
        .succeeds()
        .stdout_is_bytes(b"=\xA0=\n");
}

#[test]
fn test_fmt_width_multiplication_overflow() {
    // Beyond 2^30, `xdectoint` reports EOVERFLOW, which GNU appends as errno text
    // (measured); uutils prints no errno text.
    new_ucmd!()
        .args(&["-w", "267672676527678256"])
        .fails_with_code(1)
        .stderr_is(width_error(
            "267672676527678256",
            ": Value too large for defined data type",
        ));
}
