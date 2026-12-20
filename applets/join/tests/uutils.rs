// Ported upstream (GNU) test cases (05 G5), one ported function per upstream one, in
// upstream order. Where the port asserts what the reference does rather than what
// upstream does, it is marked `// gvnix:` and reasoned about in UPSTREAM.md.
//
// spell-checker: ignore unirec ucmd nocheck autoformat multibyte

#[cfg(unix)]
use std::fs::OpenOptions;
use std::process::Stdio;
#[cfg(unix)]
use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

use gvnix_test::util::TestScenario;
#[cfg(all(unix, not(target_os = "macos")))]
use gvnix_test::util::is_locale_available;

#[cfg(unix)]
#[test]
fn test_invalid_arg() {
    let ts = TestScenario::new("join");
    ts.ucmd().args(&["--definitely-invalid"]).fails_with_code(1);
}

#[cfg(unix)]
#[test]
fn empty_files() {
    let ts = TestScenario::new("join");
    ts.ucmd()
        .args(&["empty.txt", "empty.txt"])
        .succeeds()
        .stdout_only("");
    ts.ucmd()
        .args(&["empty.txt", "fields_1.txt"])
        .succeeds()
        .stdout_only("");
    ts.ucmd()
        .args(&["fields_1.txt", "empty.txt"])
        .succeeds()
        .stdout_only("");
}

#[cfg(unix)]
#[test]
fn empty_intersection() {
    let ts = TestScenario::new("join");
    ts.ucmd()
        .args(&["fields_1.txt", "fields_2.txt", "-2", "2"])
        .succeeds()
        .stdout_only("");
}

#[cfg(unix)]
#[test]
fn default_arguments() {
    let ts = TestScenario::new("join");
    ts.ucmd()
        .args(&["fields_1.txt", "fields_2.txt"])
        .succeeds()
        .stdout_only_fixture("default.expected");
}

#[cfg(unix)]
#[test]
fn only_whitespace_separators_merge() {
    // The file's line is `a  ,,,b`; the stage's line is ` a  ,c `. Blank
    // separators mean the keys `a` and `c` pair, and the text between them is
    // reproduced with its own separators, then the rest of both lines.
    let ts = TestScenario::new("join");
    ts.ucmd()
        .args(&["contiguous_separators.txt", "-"])
        .pipe_in(" a  ,c ")
        .succeeds()
        .stdout_only("a ,,,b ,c \n");

    // With `-t,` the same lines split on commas only: the first field of the
    // stage's line is ` a  ` and pairs with the file line's whole field.
    ts.ucmd()
        .args(&["contiguous_separators.txt", "-t", ",", "-"])
        .pipe_in(" a  ,c ")
        .succeeds()
        .stdout_only(" a  ,,,b,c \n");
}

#[cfg(unix)]
#[test]
fn different_fields() {
    let ts = TestScenario::new("join");
    ts.ucmd()
        .args(&["fields_2.txt", "fields_4.txt", "-j", "2"])
        .succeeds()
        .stdout_only_fixture("different_fields.expected");

    ts.ucmd()
        .args(&["fields_2.txt", "fields_4.txt", "-1", "2", "-2", "2"])
        .succeeds()
        .stdout_only_fixture("different_fields.expected");
}

#[cfg(unix)]
#[test]
fn different_field() {
    let ts = TestScenario::new("join");
    ts.ucmd()
        .args(&["fields_2.txt", "fields_3.txt", "-2", "2"])
        .succeeds()
        .stdout_only_fixture("different_field.expected");
}

#[cfg(unix)]
#[test]
fn out_of_bounds_fields() {
    let ts = TestScenario::new("join");
    ts.ucmd()
        .args(&["fields_1.txt", "fields_4.txt", "-1", "3", "-2", "5"])
        .succeeds()
        .stdout_only_fixture("out_of_bounds_fields.expected");

    // A field number above the range of `size_t` clamps to it (`src/join.c:660-663`,
    // `SIZE_MAX`); it never reaches the line, so the join is empty, not an error.
    ts.ucmd()
        .args(&[
            "fields_1.txt",
            "fields_4.txt",
            "-j",
            "100000000000000000000",
        ])
        .succeeds()
        .stdout_only_fixture("out_of_bounds_fields.expected");
}

#[cfg(unix)]
#[test]
fn unpaired_lines() {
    let ts = TestScenario::new("join");
    ts.ucmd()
        .args(&["fields_2.txt", "fields_3.txt", "-a", "1"])
        .succeeds()
        .stdout_only_fixture("fields_2.txt");

    ts.ucmd()
        .args(&["fields_3.txt", "fields_2.txt", "-1", "2", "-a", "2"])
        .succeeds()
        .stdout_only_fixture("unpaired_lines.expected");

    ts.ucmd()
        .args(&[
            "fields_3.txt",
            "fields_2.txt",
            "-1",
            "2",
            "-a",
            "1",
            "-a",
            "2",
        ])
        .succeeds()
        .stdout_only_fixture("unpaired_lines_outer.expected");
}

#[cfg(unix)]
#[test]
fn suppress_joined() {
    let ts = TestScenario::new("join");
    ts.ucmd()
        .args(&["fields_3.txt", "fields_2.txt", "-1", "2", "-v", "2"])
        .succeeds()
        .stdout_only_fixture("suppress_joined.expected");

    ts.ucmd()
        .args(&[
            "fields_3.txt",
            "fields_2.txt",
            "-1",
            "2",
            "-a",
            "1",
            "-v",
            "2",
        ])
        .succeeds()
        .stdout_only_fixture("suppress_joined_outer.expected");
}

#[cfg(unix)]
#[test]
fn case_insensitive() {
    let ts = TestScenario::new("join");
    ts.ucmd()
        .args(&["capitalized.txt", "fields_3.txt", "-i"])
        .succeeds()
        .stdout_only_fixture("case_insensitive.expected");
}

#[cfg(unix)]
#[test]
fn semicolon_separated() {
    let ts = TestScenario::new("join");
    ts.ucmd()
        .args(&[
            "semicolon_fields_1.txt",
            "semicolon_fields_2.txt",
            "-t",
            ";",
        ])
        .succeeds()
        .stdout_only_fixture("semicolon_separated.expected");
}

#[cfg(unix)]
#[test]
fn new_line_separated() {
    // An empty `-t` value stands for the newline itself: the whole line is
    // one field, so only identical lines pair.
    let ts = TestScenario::new("join");
    ts.ucmd()
        .args(&["-", "fields_2.txt", "-t", ""])
        .pipe_in("1 a\n1 b\n8 h\n")
        .succeeds()
        .stdout_only("1 a\n8 h\n");
}

#[cfg(unix)]
#[test]
fn tab_multi_character() {
    // gvnix: the reference quotes the offending value (`quote` from
    // `locale-strict.h`, `src/join.c:114-118`); upstream prints it bare.
    let ts = TestScenario::new("join");
    ts.ucmd()
        .args(&[
            "semicolon_fields_1.txt",
            "semicolon_fields_2.txt",
            "-t",
            "ab",
        ])
        .fails_with_code(1)
        .stderr_is("join: multi-character tab ‘ab’\n");
}

#[cfg(unix)]
#[test]
fn tab_hyphen_leading_as_separate_arg() {
    // `join`'s own optstring gives `-t` a mandatory argument (`src/join.c:72`),
    // so a value starting with `-` is taken as that value, not as a flag.
    // gvnix: quoted, as above.
    let ts = TestScenario::new("join");
    ts.ucmd()
        .args(&[
            "semicolon_fields_1.txt",
            "semicolon_fields_2.txt",
            "-t",
            "-x",
        ])
        .fails_with_code(1)
        .stderr_is("join: multi-character tab ‘-x’\n");
}

#[cfg(unix)]
#[test]
fn default_format() {
    // A field list given as one argument is split at blanks as well as commas
    // (`src/join.c:369`).
    let ts = TestScenario::new("join");
    ts.ucmd()
        .args(&["fields_1.txt", "fields_2.txt", "-o", "1.1 2.2"])
        .succeeds()
        .stdout_only_fixture("default.expected");

    ts.ucmd()
        .args(&["fields_1.txt", "fields_2.txt", "-o", "0 2.2"])
        .succeeds()
        .stdout_only_fixture("default.expected");
}

#[cfg(unix)]
#[test]
fn repeated_o_accumulates_fields() {
    // The reference keeps a field list from every `-o`, concatenated in the
    // order given (`src/join.c:381-388`); here that reverses the default.
    let ts = TestScenario::new("join");
    ts.ucmd()
        .args(&["fields_1.txt", "fields_2.txt", "-o", "2.2", "-o", "1.1"])
        .succeeds()
        .stdout_only("a 1\nb 2\nc 3\ne 5\nh 8\n");
}

#[cfg(unix)]
#[test]
fn repeated_o_ignores_auto_when_mixed() {
    // `auto` counts only when every `-o` value is `auto`
    // (`src/join.c:323-327`, `:409-416`); mixed with explicit fields it is
    // dropped.
    let ts = TestScenario::new("join");
    ts.ucmd()
        .args(&[
            "fields_1.txt",
            "fields_2.txt",
            "-o",
            "auto",
            "-o",
            "2.2 2.2 1.1",
        ])
        .succeeds()
        .stdout_only("a a 1\nb b 2\nc c 3\ne e 5\nh h 8\n");
}

#[cfg(unix)]
#[test]
fn repeated_o_auto_stays_auto() {
    let ts = TestScenario::new("join");
    ts.ucmd()
        .args(&["fields_1.txt", "fields_2.txt", "-o", "auto", "-o", "auto"])
        .succeeds()
        .stdout_only_fixture("default.expected");
}

#[cfg(unix)]
#[test]
fn unpaired_lines_format() {
    let ts = TestScenario::new("join");
    ts.ucmd()
        .args(&[
            "fields_2.txt",
            "fields_3.txt",
            "-a",
            "2",
            "-o",
            "1.2 1.1 2.4 2.3 2.2 0",
        ])
        .succeeds()
        .stdout_only_fixture("unpaired_lines_format.expected");
}

#[cfg(unix)]
#[test]
fn autoformat() {
    let ts = TestScenario::new("join");
    ts.ucmd()
        .args(&["fields_2.txt", "different_lengths.txt", "-o", "auto"])
        .succeeds()
        .stdout_only_fixture("autoformat.expected");

    ts.ucmd()
        .args(&["-", "fields_2.txt", "-o", "auto"])
        .pipe_in("1 x y z\n2 p")
        .succeeds()
        .stdout_only("1 x y z a\n2 p   b\n");

    ts.ucmd()
        .args(&["-", "fields_2.txt", "-a", "1", "-o", "auto", "-e", "."])
        .pipe_in("1 x y z\n2 p\n99 a b\n")
        .succeeds()
        .stdout_only("1 x y z a\n2 p . . b\n99 a b . .\n");
}

#[cfg(unix)]
#[test]
fn empty_format() {
    let ts = TestScenario::new("join");
    // gvnix: the reference quotes the empty spec with Locale's `quote`, which
    // renders it as a pair of curly marks (`src/join.c:884`).
    ts.ucmd()
        .args(&["fields_1.txt", "fields_2.txt", "-o", ""])
        .fails_with_code(1)
        .stderr_is("join: invalid file number in field spec: ‘’\n");
}

#[cfg(unix)]
#[test]
fn empty_key() {
    let ts = TestScenario::new("join");
    ts.ucmd()
        .args(&["fields_1.txt", "empty.txt", "-j", "2", "-a", "1", "-e", "x"])
        .succeeds()
        .stdout_only_fixture("empty_key.expected");
}

#[cfg(unix)]
#[test]
fn missing_format_fields() {
    let ts = TestScenario::new("join");
    ts.ucmd()
        .args(&[
            "fields_2.txt",
            "different_lengths.txt",
            "-o",
            "0 1.2 2.4",
            "-e",
            "x",
        ])
        .succeeds()
        .stdout_only_fixture("missing_format_fields.expected");
}

#[cfg(unix)]
#[test]
fn empty_fields_use_empty_filler() {
    let ts = TestScenario::new("join");
    let at = &ts.fixtures;

    // A blank line has no field at all: its join field is missing, so `-e`
    // fills it and the line itself prints nothing more.
    at.write("blank", "hello\n\n\n");
    ts.ucmd()
        .args(&["-e", "EMPTY", "blank", "blank"])
        .succeeds()
        .stdout_only("hello\nEMPTY\nEMPTY\nEMPTY\nEMPTY\n");

    // The same for a line of only whitespace.
    at.write("spaces", "   \n");
    ts.ucmd()
        .args(&["-e", "EMPTY", "-o", "0,1.1", "spaces", "spaces"])
        .succeeds()
        .stdout_only("EMPTY EMPTY\n");

    // A field between two adjacent separators is present but empty.
    at.write("gap", "a,,b\n");
    ts.ucmd()
        .args(&[
            "-t",
            ",",
            "-e",
            "EMPTY",
            "-o",
            "0,1.1,1.2,1.3",
            "gap",
            "gap",
        ])
        .succeeds()
        .stdout_only("a,a,EMPTY,b\n");

    ts.ucmd()
        .args(&["-t", ",", "-e", "EMPTY", "gap", "gap"])
        .succeeds()
        .stdout_only("a,EMPTY,b,EMPTY,b\n");
}

#[cfg(unix)]
#[test]
fn empty_fields_kept_without_empty_filler() {
    let ts = TestScenario::new("join");
    let at = &ts.fixtures;
    at.write("gap", "a,,b\n");

    // Without `-e` an empty field stays empty.
    ts.ucmd()
        .args(&["-t", ",", "-o", "0,1.1,1.2,1.3", "gap", "gap"])
        .succeeds()
        .stdout_only("a,a,,b\n");

    // An empty `-e` value is the same as not giving one: a missing field prints
    // nothing (`src/join.c:1106-1108`).
    ts.ucmd()
        .args(&["-t", ",", "-e", "", "-o", "0,1.1,1.2", "gap", "gap"])
        .succeeds()
        .stdout_only("a,a,\n");
}

#[cfg(unix)]
#[test]
fn nocheck_order() {
    let ts = TestScenario::new("join");
    ts.ucmd()
        .args(&["fields_1.txt", "fields_2.txt", "--nocheck-order"])
        .succeeds()
        .stdout_only_fixture("default.expected");
}

#[cfg(unix)]
#[test]
fn wrong_line_order() {
    // The default mode reports the first disorder of an input, keeps going,
    // and still emits what pairs before the check fires.
    let ts = TestScenario::new("join");
    ts.ucmd()
        .args(&["fields_2.txt", "fields_4.txt"])
        .fails_with_code(1)
        .stdout_contains("7 g f 4 fg")
        .stderr_is(
            "join: fields_4.txt:5: is not sorted: 11 g 5 gh\njoin: input is not in sorted order\n",
        );

    // `--check-order` makes the first disorder fatal, before that pair is reached.
    ts.ucmd()
        .args(&["--check-order", "fields_2.txt", "fields_4.txt"])
        .fails_with_code(1)
        .stdout_does_not_contain("7 g f 4 fg")
        .stderr_is("join: fields_4.txt:5: is not sorted: 11 g 5 gh\n");
}

#[cfg(unix)]
#[test]
fn both_files_wrong_line_order() {
    // Each input is checked independently; both warnings appear, in the order
    // the lines are reached.
    let ts = TestScenario::new("join");
    ts.ucmd().args(&["fields_4.txt", "fields_5.txt"])
        .fails_with_code(1)
        .stdout_contains("5 e 3 ef")
        .stderr_is(
            "join: fields_5.txt:4: is not sorted: 3\njoin: fields_4.txt:5: is not sorted: 11 g 5 gh\njoin: input is not in sorted order\n",
        );

    ts.ucmd()
        .args(&["--check-order", "fields_4.txt", "fields_5.txt"])
        .fails_with_code(1)
        .stdout_does_not_contain("5 e 3 ef")
        .stderr_is("join: fields_5.txt:4: is not sorted: 3\n");
}

#[cfg(unix)]
#[test]
fn headers() {
    let ts = TestScenario::new("join");
    ts.ucmd()
        .args(&["header_1.txt", "header_2.txt", "--header"])
        .succeeds()
        .stdout_only_fixture("header.expected");
}

#[cfg(unix)]
#[test]
fn headers_autoformat() {
    let ts = TestScenario::new("join");
    ts.ucmd()
        .args(&["header_1.txt", "header_2.txt", "--header", "-o", "auto"])
        .succeeds()
        .stdout_only_fixture("header_autoformat.expected");
}

#[cfg(unix)]
#[test]
fn single_file_with_header() {
    // The header line of a side with no data on the other side is still
    // emitted: it is an unpaired line of that input.
    let ts = TestScenario::new("join");
    ts.ucmd()
        .args(&["capitalized.txt", "empty.txt", "--header"])
        .succeeds()
        .stdout_is("A 1\n");
    ts.ucmd()
        .args(&["empty.txt", "capitalized.txt", "--header"])
        .succeeds()
        .stdout_is("A 1\n");
}

#[cfg(unix)]
#[test]
fn non_line_feeds() {
    let ts = TestScenario::new("join");
    ts.ucmd()
        .args(&["non-line_feeds_1.txt", "non-line_feeds_2.txt"])
        .succeeds()
        .stdout_only_fixture("non-line_feeds.expected");
}

#[cfg(unix)]
#[test]
fn non_unicode() {
    let ts = TestScenario::new("join");
    ts.ucmd()
        .args(&["non-unicode_1.bin", "non-unicode_2.bin"])
        .succeeds()
        .stdout_only_fixture("non-unicode.expected");

    // A separator given as one non-UTF-8 byte is a byte separator.
    ts.ucmd()
        .arg("-t")
        .arg(OsStr::from_bytes(&[167]))
        .arg("non-unicode_1.bin")
        .arg("non-unicode_2.bin")
        .succeeds()
        .stdout_only_fixture("non-unicode_sep.expected");

    // gvnix: two such bytes are a multi-byte tab, and the reference names it
    // in the same message as any other multi-byte value.
    ts.ucmd()
        .arg("-t")
        .arg(OsStr::from_bytes(&[167, 167]))
        .arg("non-unicode_1.bin")
        .arg("non-unicode_2.bin")
        .fails_with_code(1)
        .stderr_is("join: multi-character tab ‘\\247\\247’\n");
}

#[cfg(unix)]
#[test]
fn multibyte_sep() {
    // gvnix: a field separator must be one byte, so the reference refuses a
    // multi-byte character instead of joining on it (`src/join.c:114-118`).
    let ts = TestScenario::new("join");
    ts.ucmd()
        .args(&["-t§", "multibyte_sep_1.txt", "multibyte_sep_2.txt"])
        .fails_with_code(1)
        .stderr_is("join: multi-character tab ‘§’\n");
}

#[cfg(unix)]
#[test]
fn null_field_separators() {
    let ts = TestScenario::new("join");
    ts.ucmd()
        .args(&["-t", "\\0", "non-unicode_1.bin", "non-unicode_2.bin"])
        .succeeds()
        .stdout_only_fixture("null-sep.expected");
}

#[cfg(unix)]
#[test]
fn null_line_endings() {
    let ts = TestScenario::new("join");
    ts.ucmd()
        .args(&["-z", "non-unicode_1.bin", "non-unicode_2.bin"])
        .succeeds()
        .stdout_only_fixture("z.expected");
}

#[cfg(unix)]
#[test]
fn test_full() {
    // A failing write on the output is an error with the stage's errno text
    // (`applets/join/src/run.rs:501-507`), and the exit code is 1.
    let opened = OpenOptions::new().write(true).open("/dev/full");
    let f = match opened {
        Ok(f) => f,
        Err(_) => return,
    };
    let ts = TestScenario::new("join");
    ts.ucmd()
        .args(&["fields_1.txt", "fields_2.txt"])
        .set_stdout(Stdio::from(f))
        .fails_with_code(1)
        .stderr_contains("No space left on device");
}

#[cfg(all(unix, target_os = "linux"))]
#[test]
fn test_join_non_utf8_paths() {
    // A path is a byte string end to end: a file named with bytes outside UTF-8
    // is opened by those bytes.
    let ts = TestScenario::new("join");
    let dir = ts.fixtures.subdir.clone();
    let n1 = OsStr::from_bytes(b"test_\xff\xfe_1.txt");
    let n2 = OsStr::from_bytes(b"test_\xff\xfe_2.txt");
    let p1 = dir.join(n1);
    let p2 = dir.join(n2);
    let _ = std::fs::write(p1, "a 1");
    let _ = std::fs::write(p2, "a 2");
    ts.ucmd().arg(n1).arg(n2).succeeds().stdout_only("a 1 2\n");
}

#[cfg(unix)]
#[test]
fn join_emoji_delim_inner_key() {
    // gvnix: the reference refuses a separator that is not one byte, so this
    // never reaches the merge (`src/join.c:114-118`).
    let ts = TestScenario::new("join");
    let at = &ts.fixtures;
    at.write("file1", "a🗿b\n");
    at.write("file2", "u🗿b\n");
    ts.ucmd()
        .args(&["-t", "🗿", "-1", "2", "-2", "2", "file1", "file2"])
        .fails_with_code(1)
        .stderr_is("join: multi-character tab ‘🗿’\n");
}

#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn test_locale_collation() {
    let locale = "en_US.UTF-8";
    if !is_locale_available(locale) {
        return;
    }
    // The order check and the key comparison both go through the locale's
    // collation, which is what makes this pair of files "sorted".
    let ts = TestScenario::new("join");
    let at = &ts.fixtures;
    at.write("f1.sorted", "abc:d 2\nab:d  1\n");
    at.write("f2.sorted", "abc:d y\nab:d  x\n");
    ts.ucmd()
        .env("LC_ALL", locale)
        .args(&["--check-order", "f1.sorted", "f2.sorted"])
        .succeeds()
        .stdout_contains("abc:d 2 y")
        .stdout_contains("ab:d 1 x");
}

#[cfg(unix)]
#[test]
fn test_incompatible_fields_reports_exact_field_number() {
    let ts = TestScenario::new("join");
    // gvnix: the reference's message carries the *internal*, zero-based field
    // indices (`join.c:918` prints `%td` of the stored values), and a value
    // above that range clamps to it - so both numbers are one below what was
    // typed. Upstream reports what the user wrote.
    ts.ucmd()
        .args(&["-j", "3", "-1", "5", "/dev/null", "/dev/null"])
        .fails_with_code(1)
        .stderr_contains("incompatible join fields 2, 4");

    // A field number above the clamping range saturates, and the exact
    // saturated value reaches the message rather than a rounded one.
    for field in ["18446744073709551615", "99999999999999999999999"] {
        ts.ucmd()
            .args(&["-j", field, "-1", "5", "/dev/null", "/dev/null"])
            .fails_with_code(1)
            .stderr_contains("incompatible join fields 9223372036854775806, 4");
    }

    // Above the precision of a double but inside the range, the value still
    // reaches the message exactly.
    ts.ucmd()
        .args(&[
            "-j",
            "9007199254740993",
            "-1",
            "5",
            "/dev/null",
            "/dev/null",
        ])
        .fails_with_code(1)
        .stderr_contains("incompatible join fields 9007199254740992, 4");
}

#[cfg(unix)]
#[test]
fn test_plain_message_when_stderr_is_a_pipe() {
    // There is no snippet renderer on this surface: the message is plain
    // wherever stderr goes.
    let ts = TestScenario::new("join");
    // gvnix: the reference quotes the offending value (`join.c:918`'s `quote`).
    ts.ucmd()
        .args(&["-o", "1.2,2.x", "/dev/null", "/dev/null"])
        .fails_with_code(1)
        .stderr_is("join: invalid field number: ‘x’\n");
}

#[cfg(unix)]
#[test]
fn test_hyphen_leading_field_number_is_reported_as_invalid() {
    // An option with a mandatory argument takes the next argument even when it
    // starts with `-`: that is what join's own optstring says (`src/join.c:72`).
    // gvnix: the reference quotes the value with Locale's `quote`.
    let ts = TestScenario::new("join");
    for opt in ["-1", "-2", "-j"] {
        ts.ucmd()
            .args(&[opt, "-1", "empty.txt", "empty.txt"])
            .fails_with_code(1)
            .stderr_contains("invalid field number: ‘-1’");
    }
}
