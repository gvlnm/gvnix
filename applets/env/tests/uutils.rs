// upstream: tests/by-util/test_env.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2). Every test of `test_env.rs` that
//! touches a flag of spec card §2 is here under its upstream name; what is not ported is
//! listed under "Excluded upstream tests" in UPSTREAM.md with the reason. Run with
//! `cargo xtask uutils-tests env`.
//!
//! A port is upstream's text with the imports swapped (`uutests` → `gvnix_test`) and with
//! `// gvnix:` where upstream's expectation is not the pinned reference's. Those places are
//! collected in UPSTREAM.md, "Upstream bugs found"; the three that recur here are named once:
//!
//! * **quoting** — GNU prints a failed command as `‘x’` (locale quoting), where upstream
//!   writes `'x'`. Measured: `env -i /etc` → `env: ‘/etc’: Permission denied`.
//! * **`-S` messages** — GNU ends them at the reason, with no `at position N`
//!   (`src/env.c:423-479`). Measured: `env -S 'echo \q'` → `invalid sequence '\q' in -S`.
//! * **an empty `NAME=`** — GNU's `putenv` accepts it and prints it; upstream warns and
//!   drops it. Measured: `env -i =xyz` prints `=xyz` on stdout, exit 0, nothing on stderr.
//!
//! The `split_*` tests at the bottom are upstream's unit tests of its own splitter, in
//! `mod tests_split_iterator`. They call `env::split_iterator::split` directly; here they call
//! the ported one through the crate's `#[doc(hidden)]` module (see `src/lib.rs`), with an
//! environment closure in place of the process environment (04 §7 — an applet never reads the
//! process environment). Where GNU's splitting differs from upstream's, the case carries the
//! reference's answer and the reason (three places, all marked `gvnix: fix` in
//! `src/upstream/split_iterator.rs`).

#![allow(clippy::too_many_lines, unused_imports)]

use applet_env::upstream::{SplitError, split as split_words};
use gvnix_test::util::TestScenario;
use gvnix_test::{at_and_ucmd, new_ucmd, util_name};
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStringExt;

/// upstream: tests/by-util/test_env.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 — the
/// shell-quoting helpers of upstream's `mod tests_split_iterator`, kept verbatim. They are the
/// test's own utilities (not product code of `uu_env`), and `join` is the inverse the `split`
/// tests check themselves against.
#[derive(Clone, Copy)]
enum EscapeStyle {
    None,
    SingleQuoted,
    Mixed,
}

fn escape_style(s: &str) -> EscapeStyle {
    if s.is_empty() {
        return EscapeStyle::SingleQuoted;
    }
    let mut special = false;
    let mut newline = false;
    let mut single_quote = false;
    for c in s.chars() {
        match c {
            '\n' => {
                newline = true;
                special = true;
            }
            '\'' => {
                single_quote = true;
                special = true;
            }
            '|' | '&' | ';' | '<' | '>' | '(' | ')' | '$' | '`' | '\\' | '"' | ' ' | '\t' | '*'
            | '?' | '[' | '#' | '˜' | '=' | '%' => {
                special = true;
            }
            _ => (),
        }
    }
    if !special {
        EscapeStyle::None
    } else if newline && !single_quote {
        EscapeStyle::SingleQuoted
    } else {
        EscapeStyle::Mixed
    }
}

pub fn quote(s: &str) -> std::borrow::Cow<'_, str> {
    match escape_style(s) {
        EscapeStyle::None => s.into(),
        EscapeStyle::SingleQuoted => format!("'{s}'").into(),
        EscapeStyle::Mixed => {
            let mut quoted = String::new();
            quoted.push('\'');
            for c in s.chars() {
                if c == '\'' {
                    quoted.push_str("'\\''");
                } else {
                    quoted.push(c);
                }
            }
            quoted.push('\'');
            quoted.into()
        }
    }
}

pub fn join<I, S>(words: I) -> String
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut line = words.into_iter().fold(String::new(), |mut line, word| {
        line.push_str(quote(word.as_ref()).as_ref());
        line.push(' ');
        line
    });
    line.pop();
    line
}

/// upstream's `split(input)`, on bytes: an unset variable expands to nothing, which is the
/// environment `env.c` would use inside its option loop (before any `NAME=VALUE` operand).
fn split(input: &str) -> Result<Vec<OsString>, SplitError> {
    split_words(input.as_bytes(), &|_| None)
        .map(|words| words.into_iter().map(OsString::from_vec).collect())
}

fn split_ok(cases: &[(&str, &[&str])]) {
    for (i, &(input, expected)) in cases.iter().enumerate() {
        let expected: Vec<OsString> = expected.iter().map(OsString::from).collect();
        match split(input) {
            Err(actual) => panic!(
                "[{i}] calling split({input:?}):\nexpected: Ok({expected:?})\n  actual: Err({actual:?})\n"
            ),
            Ok(actual) => assert_eq!(
                expected, actual,
                "[{i}] After split({input:?}).unwrap()\nexpected: {expected:?}\n  actual: {actual:?}\n"
            ),
        }
    }
}

// ── the option loop ──────────────────────────────────────────────────────────────────────

#[test]
fn test_invalid_arg() {
    new_ucmd!().arg("--definitely-invalid").fails_with_code(125);
}

#[test]
#[cfg(not(windows))]
fn test_flags_after_command() {
    new_ucmd!()
        // This would cause an error if -u=v were processed because it's malformed
        .args(&["echo", "-u=v"])
        .succeeds()
        .no_stderr()
        .stdout_is("-u=v\n");

    new_ucmd!()
        // Ensure the string isn't split
        // cSpell:disable
        .args(&["printf", "%s-%s", "-Sfoo bar"])
        .succeeds()
        .no_stderr()
        .stdout_is("-Sfoo bar-");
    // cSpell:enable

    new_ucmd!()
        // Ensure -- is recognized
        .args(&["-i", "--", "-u=v"])
        .succeeds()
        .no_stderr()
        .stdout_is("-u=v\n");

    new_ucmd!()
        // Recognize echo as the command after a flag that takes a value
        .args(&["-C", "..", "echo", "-u=v"])
        .succeeds()
        .no_stderr()
        .stdout_is("-u=v\n");

    new_ucmd!()
        // Recognize echo as the command after a flag that takes an inline value
        .args(&["-C..", "echo", "-u=v"])
        .succeeds()
        .no_stderr()
        .stdout_is("-u=v\n");

    new_ucmd!()
        // Recognize echo as the command after a flag that takes a value after another flag
        .args(&["-iC", "..", "echo", "-u=v"])
        .succeeds()
        .no_stderr()
        .stdout_is("-u=v\n");

    new_ucmd!()
        // Similar to the last two combined
        .args(&["-iC..", "echo", "-u=v"])
        .succeeds()
        .no_stderr()
        .stdout_is("-u=v\n");
}

#[test]
fn test_env_help() {
    // gvnix: upstream looks for clap's `Options:` heading, which the reference does not print
    // (measured `env --help`: usage, the summary, then the option rows). What both have is
    // the usage line and every option row, which is what G11 checks.
    new_ucmd!()
        .arg("--help")
        .succeeds()
        .no_stderr()
        .stdout_contains("Usage: env [OPTION]... [-] [NAME=VALUE]... [COMMAND [ARG]...]")
        .stdout_contains("-i, --ignore-environment")
        .stdout_contains("-S, --split-string")
        .stdout_contains("A mere - implies -i.");
}

#[test]
fn test_env_version() {
    // gvnix: the reference prints `env (GNU coreutils) 9.4` and four more lines, upstream
    // prints `env <crate version>`; gvnix prints its own banner, which G11 checks, so the
    // portable part of upstream's claim is: exit 0, nothing on stderr, one `env …` line.
    let result = new_ucmd!().arg("--version").succeeds();
    result.no_stderr();
    let out = result.stdout_str();
    assert!(
        out.starts_with("env (gvnix, GNU coreutils compatible) 9.4\n"),
        "{out}"
    );
}

#[test]
#[cfg(unix)]
fn test_env_permissions() {
    // Try to execute `empty` in the test directory, that does not have exec permission.
    let (at, mut ucmd) = at_and_ucmd!();
    at.touch("empty");
    at.set_mode("empty", 0o644);
    ucmd.arg("./empty").fails_with_code(126).stderr_only(
        // gvnix: GNU quotes with the locale style (measured `env -i /etc`)
        "env: ‘./empty’: Permission denied\n",
    );
}

#[test]
fn test_echo() {
    #[cfg(windows)]
    let args = ["cmd", "/d/c", "echo"];
    #[cfg(not(windows))]
    let args = ["echo"];

    let result = new_ucmd!().args(&args).arg("FOO-bar").succeeds();

    assert_eq!(result.stdout_str().trim(), "FOO-bar");
}

#[test]
fn disallow_equals_sign_on_short_unset_option() {
    let ts = TestScenario::new(util_name!());

    // Upstream has it: an `=` (or nothing) in an unset name is refused. GNU's wording is the
    // same shape with its own quoting; the reference does the check in `unset_envvars`
    // (`env.c:173-184`), and `--split-string`'s value is not an unset name (`env.c:349`).
    //
    // gvnix: upstream expects `-u=A1B2C3` to name `A1B2C3`; glibc gives a short option
    // everything after its letter, so the name is `=A1B2C3` (measured, and the same reason
    // `-u=` names `=`). `--unset=A1B2C3` is a valid long-option value and unsets a name
    // nothing has (exit 0).
    for (flag, expected) in [
        ("-u=", "env: cannot unset ‘=’: Invalid argument\n"),
        (
            "-u=A1B2C3",
            "env: cannot unset ‘=A1B2C3’: Invalid argument\n",
        ),
        ("--unset=", "env: cannot unset ‘’: Invalid argument\n"),
    ] {
        ts.ucmd().arg(flag).fails_with_code(125).stderr_is(expected);
    }
    ts.ucmd().arg("--split-string=A1B=2C3=").succeeds();
}

// ── NAME=VALUE, -i, -u, -0 ───────────────────────────────────────────────────────────────

#[test]
fn test_single_name_value_pair() {
    new_ucmd!()
        .arg("FOO=bar")
        .succeeds()
        .stdout_str()
        .lines()
        .any(|line| line == "FOO=bar");
}

#[test]
fn test_multiple_name_value_pairs() {
    let out = new_ucmd!().arg("FOO=bar").arg("ABC=xyz").succeeds();

    assert_eq!(
        out.stdout_str()
            .lines()
            .filter(|&line| line == "FOO=bar" || line == "ABC=xyz")
            .count(),
        2
    );
}

#[test]
fn test_ignore_environment() {
    let scene = TestScenario::new(util_name!());

    scene.ucmd().arg("-i").succeeds().no_stdout();
    scene.ucmd().arg("-").succeeds().no_stdout();
}

#[test]
fn test_empty_name() {
    // gvnix: upstream warns on stderr and prints nothing. GNU's `putenv` accepts the entry,
    // so `env -i =xyz` prints it (measured).
    new_ucmd!()
        .arg("-i")
        .arg("=xyz")
        .succeeds()
        .no_stderr()
        .stdout_is("=xyz\n");
}

#[test]
fn test_empty_name_does_not_affect_other_assignments() {
    let result = new_ucmd!()
        .args(&["-i", "MOTOR=idle", "=zap", "GEARBOX=locked"])
        .succeeds();
    // gvnix: no warning line, and `=zap` is printed like any other entry (measured)
    result.no_stderr();

    // Windows sorts the environment block, so don't depend on the order.
    let mut vars: Vec<_> = result.stdout_str().lines().collect();
    vars.sort_unstable();
    assert_eq!(vars, ["=zap", "GEARBOX=locked", "MOTOR=idle"]);
}

#[test]
fn test_empty_name_and_empty_value() {
    // gvnix: `=` alone is an entry with both parts empty, printed as `=` (measured)
    new_ucmd!()
        .args(&["-i", "="])
        .succeeds()
        .no_stderr()
        .stdout_is("=\n");
}

#[test]
fn test_null_delimiter() {
    let out = new_ucmd!()
        .arg("-i")
        .arg("--null")
        .arg("FOO=bar")
        .arg("ABC=xyz")
        .succeeds()
        .stdout_move_str();

    let mut vars: Vec<_> = out.split('\0').collect();
    assert_eq!(vars.len(), 3);
    vars.sort_unstable();
    assert_eq!(vars[0], "");
    assert_eq!(vars[1], "ABC=xyz");
    assert_eq!(vars[2], "FOO=bar");
}

#[test]
fn test_unset_variable() {
    let out = TestScenario::new(util_name!())
        .ucmd()
        .env("HOME", "FOO")
        .arg("-u")
        .arg("HOME")
        .succeeds()
        .stdout_move_str();

    assert!(!out.lines().any(|line| line.starts_with("HOME=")));
}

#[test]
fn test_unset_invalid_variables() {
    // Upstream has it, with GNU's quoting (`quote()` is locale-style `‘…’`; CONTRACT_REQUEST.md
    // §4 is about the non-UTF-8 case, not this one): a name `unsetenv` refuses is
    // `cannot unset ‘NAME’: Invalid argument`, exit 125 (`env.c:173-184`).
    let fails = |var: &str| {
        new_ucmd!()
            .arg("-u")
            .arg(var)
            .fails_with_code(125)
            .no_stdout()
            .stderr_is(format!("env: cannot unset ‘{var}’: Invalid argument\n"));
    };
    fails("");
    fails("a=b");
    new_ucmd!()
        .arg("--unset=")
        .fails_with_code(125)
        .stderr_is("env: cannot unset ‘’: Invalid argument\n");
}

#[test]
fn an_invalid_unset_name_is_skipped_by_ignore_environment() {
    // The other half of GNU 9.4, which upstream has not: `env.c:824-832` calls
    // `unset_envvars()` only in the `else` branch of `ignore_environment`, so with `-i` an
    // invalid name is never attempted (measured: exit 0, no message).
    for var in ["", "a=b"] {
        new_ucmd!()
            .arg("-i")
            .arg("-u")
            .arg(var)
            .succeeds()
            .no_stdout()
            .no_stderr();
    }
    new_ucmd!()
        .arg("-i")
        .arg("--unset=")
        .succeeds()
        .no_stdout()
        .no_stderr();
}

#[test]
fn test_fail_null_with_program() {
    new_ucmd!()
        .arg("--null")
        .arg("cd")
        .fails()
        .stderr_contains("cannot specify --null (-0) with command");
}

// ── -C ───────────────────────────────────────────────────────────────────────────────────

#[test]
#[cfg(not(windows))]
fn test_change_directory() {
    // gvnix: upstream's `tempdir()` needs `tempfile`, which 04 §1 does not allow an applet's
    // tests to depend on. The scenario's own directory is a directory that is not the current
    // one, which is all the test needs. Upstream's `#[cfg(windows)]` sibling of the same name
    // is not ported (UPSTREAM.md).
    let ts = TestScenario::new(util_name!());
    let dir = std::fs::canonicalize(ts.fixtures.as_string()).unwrap();
    assert_ne!(std::env::current_dir().unwrap(), dir);

    let out = ts
        .ucmd()
        .arg("--chdir")
        .arg(&dir)
        .arg("pwd")
        .succeeds()
        .stdout_move_str();
    assert_eq!(out.trim(), dir.as_os_str());
}

#[test]
fn test_fail_change_directory() {
    let scene = TestScenario::new(util_name!());
    let some_non_existing_path = "some_nonexistent_path";
    assert!(!std::path::Path::new(some_non_existing_path).is_dir());

    let out = scene
        .ucmd()
        .arg("--chdir")
        .arg(some_non_existing_path)
        .arg("pwd")
        .fails()
        .stderr_move_str();
    assert!(out.contains("env: cannot change directory to "), "{out}");
}

// ── -S ───────────────────────────────────────────────────────────────────────────────────

#[test]
#[cfg(not(windows))] // windows has no executable "echo", its only supported as part of a batch-file
fn test_split_string_into_args_one_argument_no_quotes() {
    let scene = TestScenario::new(util_name!());

    let out = scene
        .ucmd()
        .arg("-S echo hello world")
        .succeeds()
        .stdout_move_str();
    assert_eq!(out, "hello world\n");
}

#[test]
#[cfg(not(windows))] // windows has no executable "echo", its only supported as part of a batch-file
fn test_split_string_into_args_one_argument() {
    let scene = TestScenario::new(util_name!());

    let out = scene
        .ucmd()
        .arg("-S echo \"hello world\"")
        .succeeds()
        .stdout_move_str();
    assert_eq!(out, "hello world\n");
}

#[test]
#[cfg(not(windows))] // windows has no executable "echo", its only supported as part of a batch-file
fn test_split_string_into_args_s_escaping_challenge() {
    let scene = TestScenario::new(util_name!());

    let out = scene
        .ucmd()
        .args(&[r#"-S echo "hello \"great\" world""#])
        .succeeds()
        .stdout_move_str();
    assert_eq!(out, "hello \"great\" world\n");
}

#[test]
fn test_split_string_into_args_s_escaped_c_not_allowed() {
    let scene = TestScenario::new(util_name!());

    let out = scene
        .ucmd()
        .args(&[r#"-S"\c""#])
        .fails_with_code(125)
        .stderr_move_str();
    assert_eq!(
        // gvnix: no `at position 2` (measured: `env -S 'echo "\c"'`)
        out,
        "env: '\\c' must not appear in double-quoted -S string\n"
    );
}

#[test]
#[cfg(not(windows))] // no printf available
fn test_split_string_into_args_s_whitespace_handling() {
    let scene = TestScenario::new(util_name!());

    let out = scene
        .ucmd()
        .args(&["-Sprintf x%sx\\n A \t B \x0B\x0C\r\n"])
        .succeeds()
        .stdout_move_str();
    assert_eq!(out, "xAx\nxBx\n");
}

#[test]
#[cfg(not(windows))] // no printf available
fn test_split_string_into_args_long_option_whitespace_handling() {
    let scene = TestScenario::new(util_name!());

    // gvnix: upstream reads this as `--split-string` with the rest of the token as its value.
    // glibc never splits a long option name at a space, so the whole token is an unknown
    // option (measured: `unrecognized option '--split-string printf …'`, exit 125 — and the
    // spelling with `=` and the spelling with the value as its own argument both work, which
    // is the case above and `test_split_string_option_forms_…`).
    scene
        .ucmd()
        .args(&["--split-string printf x%sx\\n A \t B \x0B\x0C\r\n"])
        .fails_with_code(125)
        .no_stdout()
        .stderr_is("env: unrecognized option '--split-string printf x%sx\\n A \t B \x0B\x0C\r\n'\nTry 'env --help' for more information.\n");
}

#[test]
#[cfg(not(windows))] // no printf available
fn test_split_string_option_forms_match_gnu_required_argument_handling() {
    let scene = TestScenario::new(util_name!());

    scene
        .ucmd()
        .args(&["-S", "printf x:%s\\n one two"])
        .succeeds()
        .stdout_is("x:one\nx:two\n");

    scene
        .ucmd()
        .args(&["--split-string", "printf x:%s\\n one two"])
        .succeeds()
        .stdout_is("x:one\nx:two\n");

    scene
        .ucmd()
        .arg("--split-string=printf x:%s\\n one two")
        .succeeds()
        .stdout_is("x:one\nx:two\n");
}

#[test]
#[cfg(not(target_vendor = "apple"))]
fn test_env_split_quoted_with_backslash_space() {
    let scene = TestScenario::new(util_name!());

    // `\_` is GNU's escaped space (`C_ESC_SPACE_CHAR`), so the word it sits in is split
    // there; the second half is the same command run again to print what it set.
    let env_bin = String::from(gvnix_test::util::get_tests_binary()) + " " + util_name!();
    let input = [
        String::from("-i"),
        String::from(r#"-SX="Y\_Z=W" "#) + env_bin.escape_default().to_string().as_str(),
    ];

    let out = scene.ucmd().args(&input).succeeds();
    // one line: the nested `env` prints the environment it was given, which `-i` and the one
    // assignment have made exactly `X=Y Z=W`
    let stdout: Vec<&str> = out.stdout_str().lines().collect();
    assert_eq!(stdout, ["X=Y Z=W"], "{stdout:?}");
}

#[test]
#[cfg(not(windows))] // no printf available
fn test_split_string_single_quotes_keep_unknown_backslash_sequences_literal() {
    let scene = TestScenario::new(util_name!());
    for s in ["\\x", "\\a", "\\`", "\\q", "\\|", "\\9"] {
        scene
            .ucmd()
            .arg(format!("-Sprintf %s '{s}'"))
            .succeeds()
            .stdout_is(s);
    }
}

#[test]
#[cfg(not(windows))] // no printf available
fn test_split_string_backslash_a_behavior_matches_gnu_quoting_context() {
    let scene = TestScenario::new(util_name!());

    scene
        .ucmd()
        .arg("-Sprintf %s '\\a'")
        .succeeds()
        .stdout_is("\\a");

    scene
        .ucmd()
        .arg("-Sprintf %s \"\\a\"")
        .fails_with_code(125)
        .no_stdout()
        .stderr_contains("invalid sequence '\\a' in -S");

    scene
        .ucmd()
        .arg("-Sprintf %s \\a")
        .fails_with_code(125)
        .no_stdout()
        .stderr_contains("invalid sequence '\\a' in -S");
}

#[test]
#[allow(clippy::cognitive_complexity)]
fn test_env_parsing_errors() {
    let ts = TestScenario::new(util_name!());

    // gvnix: GNU's wording ends at `in -S`, with no `at position N` (measured for every row
    // below with `cargo xtask gnu-run env -- -S …`).
    for (arg, message) in [
        (r"-S\|echo hallo", "invalid sequence '\\|' in -S"),
        (r"-S\a", "invalid sequence '\\a' in -S"),
        ("-S\"\\a\"", "invalid sequence '\\a' in -S"),
        (r"-S\|\&\;", "invalid sequence '\\|' in -S"),
        (r"-S\<\&\;", "invalid sequence '\\<' in -S"),
        (r"-S\>\&\;", "invalid sequence '\\>' in -S"),
        (r"-S\`\&\;", "invalid sequence '\\`' in -S"),
        (r##"-S"\`\&\;""##, "invalid sequence '\\`' in -S"),
        (r"-S\`", "invalid sequence '\\`' in -S"),
        (r#"-S"\`""#, "invalid sequence '\\`' in -S"),
    ] {
        ts.ucmd()
            .arg(arg)
            .fails_with_code(125)
            .no_stdout()
            .stderr_is(format!("env: {message}\n"));
    }

    // gvnix: upstream reports `'\u{FFFD}'` for `\` before a non-ASCII byte, and GNU prints
    // the byte it stopped on — 0xF0, raw (measured). Neither is what this answers: a usage
    // message is text in the contract (`UsageError::message`, 04 §2), so the byte reaches
    // stderr as U+FFFD. NOTES.md, "A non-UTF-8 byte in a message"; CONTRACT_REQUEST.md 4.
    let result = ts
        .ucmd()
        .args(&[r"-S\🦉"])
        .fails_with_code(125)
        .no_stdout()
        .to_owned();
    let out = result.stderr_move_bytes();
    let mut want: Vec<u8> = b"env: invalid sequence '".to_vec();
    want.push(b'\\');
    want.extend_from_slice(&[0xef, 0xbf, 0xbd]); // U+FFFD, where GNU puts the raw 0xF0
    want.extend_from_slice(b"' in -S\n");
    assert_eq!(out, want, "{}", String::from_utf8_lossy(&out));
}

#[test]
fn test_env_with_empty_executable_single_quotes() {
    let ts = TestScenario::new(util_name!());

    ts.ucmd()
        .args(&["-S''"]) // empty single quotes, considered as program name
        .fails_with_code(127)
        .no_stdout()
        // gvnix: GNU quotes the empty name with its locale style (measured)
        .stderr_is("env: ‘’: No such file or directory\n");
}

#[test]
fn test_env_with_empty_executable_double_quotes() {
    let ts = TestScenario::new(util_name!());

    ts.ucmd()
        .args(&["-S\"\""]) // empty double quotes, considered as program name
        .fails_with_code(127)
        .no_stdout()
        .stderr_is("env: ‘’: No such file or directory\n");
}

#[test]
fn test_shebang_error() {
    new_ucmd!()
        .arg("\'-v \'")
        .fails()
        .stderr_contains("use -[v]S to pass options in shebang lines");
}

#[test]
#[cfg(not(windows))]
fn test_reject_shell_style_variable_expansions() {
    for split in [
        "-Secho $TEST_VAR_12345",
        "-Secho ${TEST_VAR_12345:fallback}",
        "-Secho ${TEST_VAR_12345:-fallback}",
        "-Secho ${TEST_VAR_12345-default}",
    ] {
        new_ucmd!()
            .env("TEST_VAR_12345", "value")
            .arg(split)
            .fails_with_code(125)
            .stderr_contains("only ${VARNAME} expansion is supported");
    }
}

#[test]
#[cfg(not(windows))]
fn test_simple_braced_variable() {
    new_ucmd!()
        .env("TEST_VAR_12345", "value")
        .arg("-Secho ${TEST_VAR_12345}")
        .succeeds()
        .stdout_is("value\n");
}

#[test]
fn test_braced_variable_error_missing_closing_brace() {
    new_ucmd!()
        .arg("-Secho ${FOO")
        .fails_with_code(125)
        .stderr_contains("only ${VARNAME} expansion is supported, error at: ${FOO");
}

#[test]
fn test_braced_variable_error_rejects_default_syntax() {
    new_ucmd!()
        .arg("-Secho ${FOO:-value}")
        .fails_with_code(125)
        .stderr_contains("only ${VARNAME} expansion is supported");
}

#[test]
fn test_braced_variable_error_starts_with_digit() {
    new_ucmd!()
        .arg("-Secho ${1FOO}")
        .fails_with_code(125)
        .stderr_contains("only ${VARNAME} expansion is supported, error at: ${1FOO}");
}

#[test]
fn test_braced_variable_error_unexpected_character() {
    new_ucmd!()
        .arg("-Secho ${FOO?}")
        .fails_with_code(125)
        .stderr_contains("only ${VARNAME} expansion is supported");
}

#[test]
#[cfg(not(windows))]
fn test_emoji_env_vars() {
    new_ucmd!()
        .arg("🎯_VAR=Hello 🌍")
        .arg("printenv")
        .arg("🎯_VAR")
        .succeeds()
        .stdout_contains("Hello 🌍");
}

#[test]
#[cfg(unix)]
fn test_non_utf8_env_vars() {
    let non_utf8_value = OsString::from_vec(b"hello\x80world".to_vec());
    new_ucmd!()
        .env("NON_UTF8_VAR", &non_utf8_value)
        .succeeds()
        .stdout_contains_bytes(b"NON_UTF8_VAR=hello\x80world");
}

// ── upstream's splitter, unit-tested ─────────────────────────────────────────────────────

#[test]
fn split_empty() {
    split_ok(&[("", &[])]);
}

#[test]
fn split_initial_whitespace_is_removed() {
    split_ok(&[
        ("     a", &["a"]),
        ("\t\t\t\tbar", &["bar"]),
        ("\t \nc", &["c"]),
    ]);
}

#[test]
fn split_trailing_whitespace_is_removed() {
    split_ok(&[
        ("a  ", &["a"]),
        ("b\t", &["b"]),
        ("c\t \n \n \n", &["c"]),
        ("d\n\n", &["d"]),
    ]);
}

#[test]
fn split_carriage_return() {
    split_ok(&[("c\ra\r'\r'\r", &["c", "a", "\r"])]);
}

#[test]
fn split_() {
    split_ok(&[("\\'\\'", &["''"])]);
}

#[test]
fn split_single_quotes() {
    split_ok(&[
        (r"''", &[r""]),
        (r"'a'", &[r"a"]),
        (r"'\\'", &[r"\"]),
        (r"' \\ '", &[r" \ "]),
        (r"'#'", &[r"#"]),
    ]);
}

#[test]
fn split_double_quotes() {
    split_ok(&[
        (r#""""#, &[""]),
        (r#""""""#, &[""]),
        (r#""a b c' d""#, &["a b c' d"]),
        (r#""\$""#, &["$"]),
        (r#""`""#, &["`"]),
        (r#""\"""#, &["\""]),
        (r#""\\""#, &["\\"]),
        ("\"\n\"", &["\n"]),
    ]);
    assert_eq!(
        split("\"\\\n\""),
        Err(SplitError::EnvInvalidSequenceBackslashXInMinusS(b'\n'))
    );
}

#[test]
fn split_unquoted() {
    split_ok(&[
        (r"\\|\\&\\;", &[r"\|\&\;"]),
        (r"\\<\\>", &[r"\<\>"]),
        (r"\\(\\)", &[r"\(\)"]),
        (r"\$", &[r"$"]),
        (r#"\""#, &[r#"""#]),
        (r"\'", &[r"'"]),
        ("a\nb\nc", &["a", "b", "c"]),
        ("foo bar baz", &["foo", "bar", "baz"]),
    ]);
    // gvnix: fix — upstream treats `\<newline>` as a line continuation, so `\<newline>` and
    // `a\<newline>b\<newline>c` both split or join text. GNU rejects them (measured:
    // `env -S 'echo a\<newline>b'` → `invalid sequence '\<newline>' in -S`, exit 125), which
    // is what the two cases below say.
    assert_eq!(
        split("\\\n"),
        Err(SplitError::EnvInvalidSequenceBackslashXInMinusS(b'\n'))
    );
    assert_eq!(
        split(" \\\n \n"),
        Err(SplitError::EnvInvalidSequenceBackslashXInMinusS(b'\n'))
    );
    assert_eq!(
        split("a\\\nb\\\nc"),
        Err(SplitError::EnvInvalidSequenceBackslashXInMinusS(b'\n'))
    );
}

#[test]
fn split_trailing_backslash() {
    // gvnix: upstream's error carries the position and the state it came from, which GNU does
    // not print; ours carries what its message needs and nothing else.
    assert_eq!(
        split("\\"),
        Err(SplitError::EnvInvalidBackslashAtEndOfStringInMinusS)
    );
    assert_eq!(
        split(" \\"),
        Err(SplitError::EnvInvalidBackslashAtEndOfStringInMinusS)
    );
    assert_eq!(
        split("a\\"),
        Err(SplitError::EnvInvalidBackslashAtEndOfStringInMinusS)
    );
}

#[test]
fn split_errors() {
    // gvnix: GNU names the quote that is missing and nothing else — no position (measured
    // `env -S 'echo "a'` → `no terminating quote in -S string`).
    assert_eq!(split("'abc"), Err(SplitError::EnvMissingClosingQuote('\'')));
    assert_eq!(split("\""), Err(SplitError::EnvMissingClosingQuote('"')));
    assert_eq!(split("'\\"), Err(SplitError::EnvMissingClosingQuote('\'')));
    // `$` inside double quotes is read as a reference before the closing quote is looked
    // for, which is what the reference answers too (measured: `env -S 'echo "$'` →
    // `only ${VARNAME} expansion is supported, error at: $`)
    assert_eq!(split("\"$"), Err(SplitError::EnvVariableSyntax(1)));
    assert_eq!(split(r#""$""#), Err(SplitError::EnvVariableSyntax(1)));
}

#[test]
fn split_error_fail_with_unknown_escape_sequences() {
    assert_eq!(
        split("\\a"),
        Err(SplitError::EnvInvalidSequenceBackslashXInMinusS(b'a'))
    );
    assert_eq!(
        split("\"\\a\""),
        Err(SplitError::EnvInvalidSequenceBackslashXInMinusS(b'a'))
    );
    assert_eq!(split("'\\a'"), Ok(vec![OsString::from("\\a")]));
    assert_eq!(split("'\\`'"), Ok(vec![OsString::from("\\`")]));
    assert_eq!(
        split(r#""\a""#),
        Err(SplitError::EnvInvalidSequenceBackslashXInMinusS(b'a'))
    );
    // gvnix: the byte, not U+FFFD — GNU prints `%c` of the byte after the backslash.
    assert_eq!(
        split(r"\🦉"),
        Err(SplitError::EnvInvalidSequenceBackslashXInMinusS(0xf0))
    );
}

#[test]
fn split_comments() {
    split_ok(&[
        (r" x # comment ", &["x"]),
        (r" w1#w2 ", &["w1#w2"]),
        (r"'not really a # comment'", &["not really a # comment"]),
    ]);
    // gvnix: fix — upstream reads a comment to the end of the *line* and goes on with the
    // next one, so it answers `["a", "b"]` here. GNU jumps to the end of the whole string
    // (`goto eos`, `src/env.c:393-396`; measured: `env -S 'echo a #b'` runs `echo a`).
    split_ok(&[(" a # very long comment \n b # another comment", &["a"])]);
}

#[test]
fn test_quote() {
    assert_eq!(quote(""), "''");
    assert_eq!(quote("'"), "''\\'''");
    assert_eq!(quote("abc"), "abc");
    assert_eq!(quote("a \n  b"), "'a \n  b'");
    assert_eq!(quote("X'\nY"), "'X'\\''\nY'");
}

#[test]
fn test_join() {
    assert_eq!(join(["a", "b", "c"]), "a b c");
    assert_eq!(join([" ", "$", "\n"]), "' ' '$' '\n'");
}

#[test]
fn join_followed_by_split_is_identity() {
    let cases: Vec<&[&str]> = vec![
        &["a"],
        &["python", "-c", "print('Hello world!')"],
        &["echo", " arg with spaces ", "arg \' with \" quotes"],
        &["even newlines are quoted correctly\n", "\n", "\n\n\t "],
        &["$", "`test`"],
        &["cat", "~user/log*"],
        &["test", "'a \"b", "\"X'"],
        &["empty", "", "", ""],
    ];
    for argv in cases {
        let args = join(argv);
        let expected: Vec<OsString> = argv.iter().map(OsString::from).collect();
        assert_eq!(split(&args).unwrap(), expected, "{args:?}");
    }
}
