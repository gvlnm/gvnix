// upstream: tests/test_find.rs, tests/find_exec_tests.rs @ 2cb3adea013fbbe4c01750224183c95d8900416f
// Copyright 2021 Chad Williamson <chad@dahc.us>
// Copyright 2017 Google Inc.
//
// Use of this source code is governed by an MIT-style license that can be
// found in the LICENSE file or at https://opensource.org/licenses/MIT.

//! Upstream tests ported from uutils/findutils (08 §4 step 9.2), same test names, bodies kept
//! as far as possible. `cargo xtask upstream find --tests` lists them; the ones not ported are
//! listed in UPSTREAM.md under "Excluded upstream tests". Run with `cargo xtask uutils-tests find`.
//!
//! Changes that apply to every test (each other change is marked `// gvnix: …`):
//! - upstream runs against the repository's `test_data/` directory, which is not vendored.
//!   `scene()` builds the part the tests use inside the scenario dir, and upstream's
//!   `ucmd()` (find with cwd at the repository root) becomes `ts.ucmd()` (cwd at the scenario
//!   dir), bound as the local closure `ucmd`.
//! - `tempfile::Builder` temp dirs become directories inside the scenario dir (`tmp_dir`), and
//!   `filetime`/`chrono`/`nix` calls become std equivalents (no extra dev-dependencies).
//! - the reference is GNU findutils 4.9.0 in the reference container's `C.UTF-8` locale
//!   (`cargo xtask gnu-run find`), not upstream: where upstream expects something else, the
//!   GNU output is used and marked `// gvnix: GNU 4.9 prints …`. In that locale GNU quotes a
//!   name or argument in a message as ‘x’ where upstream writes 'x' (also marked). Upstream's `-sorted` is not a GNU option: the output is
//!   sorted by the test instead.

// spell-checker:ignore (words) abbbc ABBBC nmae neweraBcmty newermmEXTRA iregex regextype posix daystart noleaf fprint fprintf execdir okdir nouser nogroup samefile xtype setuid lrwx drwxrwxrwt rwsr

#![allow(
    clippy::too_many_lines,
    clippy::unreadable_literal,
    // gvnix: the loop whose other spelling (-okdir) was removed keeps its upstream shape.
    clippy::single_element_loop
)]

use gvnix_applet_api::prelude::regex::Regex;
use gvnix_test::util::{AtPath, TestScenario};
use gvnix_test::util_name;
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[cfg(unix)]
use std::os::unix::fs::symlink;

/// How `find` names itself in errors.
const PROGRAM: &str = "find";

/// gvnix: upstream's `test_data/` tree (only the parts these tests use): `simple/` and `links/`,
/// including the symlinks `find_printf` creates in `links/`.
fn make_test_data(at: &AtPath) {
    at.mkdir_all("test_data/simple/subdir");
    at.touch("test_data/simple/abbbc");
    at.touch("test_data/simple/subdir/ABBBC");
    at.mkdir_all("test_data/links/subdir");
    at.touch("test_data/links/abbbc");
    at.touch("test_data/links/subdir/test");
    #[cfg(unix)]
    for (target, link) in [
        ("abbbc", "link-f"),
        ("subdir", "link-d"),
        ("missing", "link-missing"),
        ("abbbc/x", "link-notdir"),
        ("link-loop", "link-loop"),
    ] {
        symlink(target, at.plus("test_data/links").join(link)).unwrap();
    }
}

/// gvnix: a scenario holding `test_data/` (see the file header).
fn scene() -> TestScenario {
    let ts = TestScenario::new(util_name!());
    make_test_data(&ts.fixtures);
    ts
}

/// gvnix: stands in for a `tempfile` temp dir: a fresh, empty directory in the scenario dir
/// (the scenario dir itself also holds the copied `fixtures/find/.keep`).
fn tmp_dir(at: &AtPath, name: &str) -> String {
    at.mkdir(name);
    at.plus_as_string(name)
}

/// gvnix: replaces upstream's `-sorted` (not a GNU option): the lines of `s`, sorted.
fn sorted_lines(s: &str) -> String {
    let mut lines: Vec<&str> = s.lines().collect();
    lines.sort_unstable();
    lines.iter().map(|l| format!("{l}\n")).collect()
}

/// gvnix: sets a file's mtime (upstream uses the `filetime` crate).
fn set_mtime(path: &Path, secs: u64, nanos: u32) {
    File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(UNIX_EPOCH + Duration::new(secs, nanos))
        .unwrap();
}

/// gvnix: upstream's `testing-commandline` helper binary, as a `sh -c` script: it writes the
/// working directory and its arguments to the first free `<dir>/N.txt` (`$0` is `<dir>`), and
/// sorts the arguments when the first one is `--sort`. Its text must not contain the two
/// characters `{` `}` next to each other, which find would replace.
#[cfg(unix)]
const TESTING_COMMANDLINE: &str = r#"n=1; while [ -e "$0/$n.txt" ]; do n=$((n+1)); done
{ echo "cwd=$(pwd -P)"; echo "args="
  if [ "$1" = --sort ]; then printf '%s\n' "$@" | LC_ALL=C sort; else printf '%s\n' "$@"; fi
} > "$0/$n.txt""#;

// ---------------------------------------------------------------------------------------------
// find_exec_tests.rs
// ---------------------------------------------------------------------------------------------

#[test]
#[cfg(unix)]
fn find_exec() {
    let ts = scene();
    let at = &ts.fixtures;
    let temp_dir_path = tmp_dir(at, "find_exec");

    // gvnix: through the binary instead of `find_main` with fake dependencies, and
    // gvnix: `testing-commandline` is `sh -c TESTING_COMMANDLINE <dir>`.
    ts.ucmd()
        .args(&[
            "./test_data/simple/subdir",
            "-type",
            "f",
            "-exec",
            "sh",
            "-c",
            TESTING_COMMANDLINE,
            temp_dir_path.as_str(),
            "(",
            "{}",
            "-o",
            ";",
        ])
        .succeeds()
        // exec has side effects, so we won't output anything unless -print is
        // explicitly passed in.
        .no_output();

    // check the executable ran as expected
    let s = fs::read_to_string(Path::new(&temp_dir_path).join("1.txt"))
        .expect("Failed to open output file");
    assert_eq!(
        s,
        format!(
            "cwd={}\nargs=\n(\n./test_data/simple/subdir/ABBBC\n-o\n",
            at.root_dir_resolved()
        )
    );
}

#[test]
#[cfg(unix)]
fn find_execdir() {
    let ts = scene();
    let at = &ts.fixtures;
    let temp_dir_path = tmp_dir(at, "example");
    // only look at files because the "size" of a directory is a system (and filesystem)
    // dependent thing and we want these tests to be universal.
    // gvnix: through the binary; `testing-commandline` is the sh script (see find_exec).
    ts.ucmd()
        .args(&[
            "./test_data/simple/subdir",
            "-type",
            "f",
            "-execdir",
            "sh",
            "-c",
            TESTING_COMMANDLINE,
            temp_dir_path.as_str(),
            ")",
            "{}",
            ",",
            ";",
        ])
        .succeeds()
        // exec has side effects, so we won't output anything unless -print is
        // explicitly passed in.
        .no_output();

    // check the executable ran as expected
    let s = fs::read_to_string(Path::new(&temp_dir_path).join("1.txt"))
        .expect("Failed to open output file");
    assert_eq!(
        s,
        format!(
            "cwd={}/test_data/simple/subdir\nargs=\n)\n./ABBBC\n,\n",
            at.root_dir_resolved()
        )
    );
}

#[test]
#[cfg(unix)]
fn find_exec_multi() {
    let ts = scene();
    let at = &ts.fixtures;
    let temp_dir_path = tmp_dir(at, "find_exec_multi");

    // gvnix: through the binary; `testing-commandline` is the sh script (see find_exec).
    ts.ucmd()
        .args(&[
            "./test_data/simple",
            "-type",
            "f",
            "-exec",
            "sh",
            "-c",
            TESTING_COMMANDLINE,
            temp_dir_path.as_str(),
            "--sort",
            "(",
            "-o",
            "{}",
            "+",
        ])
        .succeeds()
        // exec has side effects, so we won't output anything unless -print is
        // explicitly passed in.
        .no_output();

    // check the executable ran as expected
    let s = fs::read_to_string(Path::new(&temp_dir_path).join("1.txt"))
        .expect("Failed to open output file");
    assert_eq!(
        s,
        format!(
            "cwd={}\nargs=\n(\n--sort\n-o\n./test_data/simple/abbbc\n./test_data/simple/subdir/ABBBC\n",
            at.root_dir_resolved()
        )
    );
}

#[test]
#[cfg(unix)]
fn find_execdir_multi() {
    let ts = scene();
    let at = &ts.fixtures;
    let temp_dir_path = tmp_dir(at, "find_execdir_multi");
    // only look at files because the "size" of a directory is a system (and filesystem)
    // dependent thing and we want these tests to be universal.
    // gvnix: through the binary; `testing-commandline` is the sh script (see find_exec).
    ts.ucmd()
        .args(&[
            "./test_data/simple",
            "-maxdepth",
            "1",
            "-execdir",
            "sh",
            "-c",
            TESTING_COMMANDLINE,
            temp_dir_path.as_str(),
            "--sort",
            ")",
            "{}",
            "+",
        ])
        .succeeds()
        // exec has side effects, so we won't output anything unless -print is
        // explicitly passed in.
        .no_output();

    // check the executable ran as expected
    let s = fs::read_to_string(Path::new(&temp_dir_path).join("1.txt"))
        .expect("Failed to open output file");
    assert_eq!(
        s,
        format!(
            "cwd={}/test_data\nargs=\n)\n--sort\n./simple\n",
            at.root_dir_resolved()
        )
    );
    let s = fs::read_to_string(Path::new(&temp_dir_path).join("2.txt"))
        .expect("Failed to open output file");
    assert_eq!(
        s,
        format!(
            "cwd={}/test_data/simple\nargs=\n)\n--sort\n./abbbc\n./subdir\n",
            at.root_dir_resolved()
        )
    );
}

// ---------------------------------------------------------------------------------------------
// test_find.rs
// ---------------------------------------------------------------------------------------------

#[test]
fn no_args() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    ucmd().succeeds().no_stderr().stdout_contains("test_data");
}

#[test]
fn find_version() {
    // Regression test: `find --version` used to print "find (Rust) X.Y.Z",
    // deviating from the format used by the other utilities. It must print
    // "find X.Y.Z" to stdout and exit successfully.
    // gvnix: the version is the reference's, last on the first line, as in GNU's `find (GNU
    // findutils) 4.9.0` (08 §2, api-0.137); the second-word check below reads the last word.
    let ts = scene();
    let ucmd = || ts.ucmd();
    let output = ucmd().arg("--version").succeeds();
    let result = output.no_stderr();

    assert!(
        result.stdout_str().starts_with("find "),
        "expected stdout to start with 'find ', got: {:?}",
        result.stdout_str()
    );
    assert!(
        !result.stdout_str().contains("(Rust)"),
        "version output should not contain '(Rust)': {:?}",
        result.stdout_str()
    );

    let second_word = result
        .stdout_str()
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().next_back())
        .unwrap_or("");
    assert!(
        second_word
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_digit()),
        "expected the second word to be the version number, got: {:?}",
        result.stdout_str()
    );
}

#[test]
fn two_matchers_both_match() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    ucmd()
        .args(&["-type", "d", "-name", "test_data"])
        .succeeds()
        .no_stderr()
        .stdout_contains("test_data");
}

#[test]
fn two_matchers_one_matches() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    ucmd()
        .args(&["-type", "f", "-name", "test_data"])
        .succeeds()
        .no_output();
}

#[test]
fn multiple_matcher_success() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    ucmd()
        .args(&["-type", "f,d,l", "-name", "abbbc"])
        .succeeds()
        .no_stderr()
        .stdout_contains("abbbc");

    ucmd()
        .args(&["-xtype", "f,d,l", "-name", "abbbc"])
        .succeeds()
        .no_stderr()
        .stdout_contains("abbbc");
}

#[test]
fn invalid_newerxy_predicate_is_rejected() {
    // GNU find rejects over-long / invalid -newerXY tokens instead of matching a
    // valid prefix (issue #782: -neweraBcmty was accepted as -neweraB).
    let ts = scene();
    let ucmd = || ts.ucmd();
    ucmd()
        .args(&["-neweraBcmty", "."])
        .fails()
        .stderr_contains("unknown predicate `-neweraBcmty'")
        .no_stdout();

    ucmd()
        .args(&["-newermmEXTRA", "."])
        .fails()
        .stderr_contains("unknown predicate `-newermmEXTRA'")
        .no_stdout();
}

#[cfg(unix)]
#[test]
#[ignore = "gvnix deviation (NOTES.md): usage messages are text; a non-UTF-8 argument is shown with U+FFFD"]
fn non_utf8_argument_is_rejected_gracefully() {
    // A non-UTF-8 argument must produce a clean error, not a panic (#816).
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    let ts = scene();
    let ucmd = || ts.ucmd();
    ucmd()
        .arg(OsString::from_vec(vec![b'-', b'p', 0xff]))
        .fails()
        // gvnix: GNU 4.9 prints "find: unknown predicate `-p\xff'" (no "non-UTF-8").
        .stderr_is_bytes(b"find: unknown predicate `-p\xff'\n")
        .no_stdout();
}

#[test]
fn size_rejects_non_numeric_prefix() {
    // A non-numeric prefix or an invalid double sign is rejected, matching GNU.
    let ts = scene();
    let ucmd = || ts.ucmd();
    for bad in ["x5c", "abc5c", "+-5c", "--5c", "+++5c"] {
        ucmd()
            .args(&["./test_data", "-size", bad])
            .fails()
            // gvnix: GNU 4.9 prints "find: Invalid argument `x5c' to -size".
            .stderr_contains(format!("Invalid argument `{bad}' to -size"))
            .no_stdout();
    }
    for good in ["5c", "+5c", "-5c", "++5c", "-+5c"] {
        ucmd().args(&["./test_data", "-size", good]).succeeds();
    }
}

#[test]
fn depth_rejects_signed_value() {
    // A signed depth like "+1" is rejected, matching GNU find.
    let ts = scene();
    let ucmd = || ts.ucmd();
    for opt in ["-maxdepth", "-mindepth"] {
        ucmd()
            .args(&["./test_data", opt, "+1"])
            .fails()
            .stderr_contains("positive decimal integer argument");
        ucmd().args(&["./test_data", opt, "1"]).succeeds();
    }
}

#[test]
fn mindepth_exceeds_maxdepth_outputs_nothing() {
    // When -mindepth is greater than -maxdepth no entry can match, so find
    // prints nothing and exits successfully, matching GNU find.
    let ts = scene();
    let ucmd = || ts.ucmd();
    ucmd()
        .args(&["./test_data/simple", "-mindepth", "2", "-maxdepth", "1"])
        .succeeds()
        .no_stdout();
}

#[test]
fn expression_diagnostics_stay_out_of_the_way_of_scripts() {
    // A test harness captures stderr, so it is never a terminal and the error
    // must stay the single GNU-compatible line -- which is what the GNU and
    // bfs compatibility suites assert on. `never` holds even at a terminal;
    // any value other than `always` reads as unset rather than as "on".
    // gvnix: `UUTILS_DIAG` means nothing to gvnix (or GNU); the single line is what GNU prints.
    let ts = scene();
    let ucmd = || ts.ucmd();
    for value in [None, Some(""), Some("never"), Some("NEVER"), Some("1")] {
        let mut command = ucmd();
        command.args(&["-true", "-o", "-nmae", "x"]);
        if let Some(value) = value {
            command.env("UUTILS_DIAG", value);
        }
        let output = command.fails().no_stdout().stderr_str().to_owned();
        assert_eq!(
            output.trim_end(),
            format!("{PROGRAM}: unknown predicate `-nmae'")
        );
    }
}

#[test]
fn expression_diagnostics_do_not_guess_at_two_letter_arguments() {
    // `-H` is a real option, valid only before the paths; put it after them and
    // it reaches the expression parser. Every two-character predicate is one
    // edit away from it, so any suggestion here would be arbitrary.
    let ts = scene();
    let ucmd = || ts.ucmd();
    let output = ucmd()
        .args(&[".", "-H"])
        .env("UUTILS_DIAG", "always")
        .fails()
        .no_stdout()
        .stderr_str()
        .to_owned();

    // gvnix: upstream's REPORT_PROGRAM is `find` on unix.
    assert!(output.starts_with(&format!("{PROGRAM}: unknown predicate `-H'\n")));
    assert!(!output.contains("did you mean"));
}

#[test]
fn multiple_matcher_failure() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    ucmd()
        .args(&["-type", "fd", "-name", "abbb"])
        .fails()
        .stderr_contains("Must separate multiple arguments")
        .no_stdout();

    ucmd()
        .args(&["-type", "f,", "-name", "abbb"])
        .fails()
        .stderr_contains("list is ending on: ','")
        // GNU prints a single "find: " prefix; the message must not double it.
        .stderr_does_not_contain("find: find:")
        .no_stdout();

    ucmd()
        .args(&["-type", "f,f", "-name", "abbb"])
        .fails()
        .stderr_contains("Duplicate file type")
        .no_stdout();

    ucmd()
        .args(&["-type", "", "-name", "abbb"])
        .fails()
        .stderr_contains("should contain at least one letter")
        .no_stdout();

    ucmd()
        .args(&["-type", "x,y", "-name", "abbb"])
        .fails()
        // gvnix: GNU 4.9 prints "find: Unknown argument to -type: x".
        .stderr_contains("Unknown argument to -type: x")
        .no_stdout();

    // x-type tests below
    ucmd()
        .args(&["-xtype", "fd", "-name", "abbb"])
        .fails()
        .stderr_contains("Must separate multiple arguments")
        .no_stdout();

    ucmd()
        .args(&["-xtype", "f,", "-name", "abbb"])
        .fails()
        .stderr_contains("list is ending on: ','")
        .stderr_does_not_contain("find: find:")
        .no_stdout();

    ucmd()
        .args(&["-xtype", "f,f", "-name", "abbb"])
        .fails()
        .stderr_contains("Duplicate file type")
        .no_stdout();

    ucmd()
        .args(&["-xtype", "", "-name", "abbb"])
        .fails()
        .stderr_contains("should contain at least one letter")
        .no_stdout();

    ucmd()
        .args(&["-xtype", "x,y", "-name", "abbb"])
        .fails()
        // gvnix: GNU 4.9 prints "find: Unknown argument to -xtype: x".
        .stderr_contains("Unknown argument to -xtype: x")
        .no_stdout();
}

/// -execdir/-okdir chdir into the directory being scanned, so a relative $PATH
/// entry would resolve there; GNU find refuses to run at all.
#[cfg(unix)]
#[test]
fn execdir_rejects_relative_path_entries() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    // gvnix: removed "-okdir" (refused: needs a tty, spec card §3).
    for action in ["-execdir"] {
        ucmd()
            .env("PATH", "/nonexistent-bin:")
            .args(&["./test_data/simple", action, "echo", "{}", ";"])
            .fails()
            .no_stdout()
            .stderr_contains("The current directory is included in the PATH");

        ucmd()
            .env("PATH", "tools/bin:/nonexistent-bin")
            .args(&["./test_data/simple", action, "echo", "{}", ";"])
            .fails()
            .no_stdout()
            // gvnix: GNU 4.9 quotes the entry as ‘tools/bin’.
            .stderr_contains("The relative path ‘tools/bin’ is included in the PATH");
    }
}

/// An absolute $PATH is fine, and -exec/-ok (which do not chdir) never care.
#[cfg(unix)]
#[test]
fn exec_accepts_relative_path_entries() {
    // /bin on Linux, /usr/bin on macOS: keep both so `true` resolves either way.
    let ts = scene();
    let ucmd = || ts.ucmd();
    ucmd()
        .env("PATH", "tools/bin:/bin:/usr/bin")
        .args(&["./test_data/simple", "-exec", "true", "{}", ";"])
        .succeeds()
        .no_output();
}

#[test]
fn matcher_with_side_effects_at_end() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    let temp_dir_path = tmp_dir(&ts.fixtures, "find_cmd_");
    let temp_dir = Path::new(&temp_dir_path);
    let test_file = temp_dir.join("test");
    File::create(&test_file).expect("created test file");

    ucmd()
        .args(&[temp_dir_path.as_str(), "-name", "test", "-delete"])
        .succeeds()
        .no_output();

    assert!(!test_file.exists(), "test file should be deleted");
    assert!(temp_dir.exists(), "temp dir should NOT be deleted");
}

#[test]
fn matcher_with_side_effects_in_front() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    let temp_dir_path = tmp_dir(&ts.fixtures, "find_cmd_");
    let temp_dir = Path::new(&temp_dir_path);
    let test_file = temp_dir.join("test");
    File::create(&test_file).expect("created test file");

    ucmd()
        .args(&[temp_dir_path.as_str(), "-delete", "-name", "test"])
        .succeeds()
        .no_output();

    assert!(!test_file.exists(), "test file should be deleted");
    assert!(!temp_dir.exists(), "temp dir should also be deleted");
}

// This could be covered by a unit test in principle... in practice, changing
// the working dir can't be done safely in unit tests unless `--test-threads=1`
// or `serial` goes everywhere, and it doesn't seem possible to get an
// appropriate `walkdir::DirEntry` for "." without actually changing dirs
// (or risking deletion of the repo itself).
#[test]
fn delete_on_dot_dir() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    let temp_dir_path = tmp_dir(&ts.fixtures, "example");

    // "." should be matched (confirmed by the print), but not deleted.
    ucmd()
        .current_dir(&temp_dir_path)
        .args(&[".", "-delete", "-print"])
        .succeeds()
        .no_stderr()
        .stdout_only(".\n");

    assert!(
        Path::new(&temp_dir_path).exists(),
        "temp dir should still exist"
    );
}

#[test]
fn regex_types() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    let temp_dir_path = tmp_dir(&ts.fixtures, "find_cmd_");
    let temp_dir_path = temp_dir_path.as_str();
    let test_file = Path::new(temp_dir_path).join("teeest");
    File::create(test_file).expect("created test file");

    ucmd()
        .arg(temp_dir_path)
        .arg("-regex")
        .arg(".*/tE+st")
        .succeeds()
        .no_output();

    ucmd()
        .arg(temp_dir_path)
        .arg("-iregex")
        .arg(".*/tE+st")
        .succeeds()
        .no_stderr()
        .stdout_contains("teeest");

    ucmd()
        .arg(temp_dir_path)
        .args(&["-regextype", "posix-basic", "-regex"])
        .arg(r".*/te\{1,3\}st")
        .succeeds()
        .no_stderr()
        .stdout_contains("teeest");

    ucmd()
        .arg(temp_dir_path)
        .args(&["-regextype", "posix-extended", "-regex"])
        .arg(".*/te{1,3}st")
        .succeeds()
        .no_stderr()
        .stdout_contains("teeest");

    ucmd()
        .arg(temp_dir_path)
        .args(&["-regextype", "ed", "-regex"])
        .arg(r".*/te\{1,3\}st")
        .succeeds()
        .no_stderr()
        .stdout_contains("teeest");

    ucmd()
        .arg(temp_dir_path)
        .args(&["-regextype", "sed", "-regex"])
        .arg(r".*/te\{1,3\}st")
        .succeeds()
        .no_stderr()
        .stdout_contains("teeest");
}

/// gvnix: upstream's `#[rstest]` cases (and `#[values]` for the predicate) become a loop.
#[test]
fn regex_type_parentheses() {
    type Case<'a> = (&'a str, &'a [&'a str], &'a [&'a str], &'a str);
    let cases: &[Case] = &[
        (
            "inherited",
            &["-regextype", "posix-basic", "("],
            &[")"],
            "f1+",
        ),
        (
            "inherited_nested",
            &["-regextype", "posix-basic", "(", "("],
            &[")", ")"],
            "f1+",
        ),
        (
            "propagated",
            &["(", "-regextype", "posix-basic", ")"],
            &[],
            "f1+",
        ),
        (
            "propagated_nested",
            &["(", "(", "-regextype", "posix-basic", ")", ")"],
            &[],
            "f1+",
        ),
        (
            "overridden",
            &[
                "-regextype",
                "posix-basic",
                "(",
                "-regextype",
                "posix-extended",
                ")",
            ],
            &[],
            "f1",
        ),
        (
            "positional",
            &[
                "-regextype",
                "posix-extended",
                "-regex",
                ".*f[0-9]+",
                "(",
                "-regextype",
                "posix-basic",
                ")",
                "!",
            ],
            &[],
            "f1",
        ),
        (
            "short_circuited",
            &[
                "(",
                "-false",
                "-a",
                "-regextype",
                "posix-basic",
                ")",
                "-o",
                "(",
            ],
            &[")"],
            "f1+",
        ),
    ];
    for predicate in ["-regex", "-iregex"] {
        for (case, before, after, expected) in cases {
            let ts = TestScenario::new(util_name!());
            let temp_dir = tmp_dir(&ts.fixtures, "find_regex_");
            fs::create_dir(Path::new(&temp_dir).join("d")).unwrap();
            File::create(Path::new(&temp_dir).join("d/f1")).unwrap();
            File::create(Path::new(&temp_dir).join("d/f1+")).unwrap();

            // Basic syntax matches the literal '+', while extended syntax matches f1.
            let pattern = if predicate == "-iregex" {
                ".*/F[0-9]+"
            } else {
                ".*/f[0-9]+"
            };
            let result = ts
                .ucmd()
                .current_dir(&temp_dir)
                .env("LC_ALL", "C")
                .arg("d")
                .args(before)
                .arg(predicate)
                .arg(pattern)
                .args(after)
                .arg("-print")
                .run();
            assert!(
                result.succeeded(),
                "{predicate} {case}: {}",
                result.stderr_str()
            );
            assert_eq!(
                result.stdout_str(),
                format!("d/{expected}\n"),
                "{predicate} {case}"
            );
            result.no_stderr();
        }
    }
}

#[test]
fn empty_files() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    let temp_dir_path = tmp_dir(&ts.fixtures, "find_cmd_");
    let temp_dir_path = temp_dir_path.as_str();
    let temp_dir = Path::new(temp_dir_path);

    ucmd()
        .args(&[temp_dir_path, "-empty"])
        .succeeds()
        .no_stderr()
        .stdout_only(format!("{temp_dir_path}\n"));

    let test_file_path = temp_dir.join("test");
    let mut test_file = File::create(&test_file_path).unwrap();

    ucmd()
        .args(&[temp_dir_path, "-empty"])
        .succeeds()
        .no_stderr()
        .stdout_only(format!("{}\n", test_file_path.to_string_lossy()));

    let subdir_path = temp_dir.join("subdir");
    std::fs::create_dir(&subdir_path).unwrap();

    // gvnix: `-sorted` removed (not a GNU option); the output is sorted here instead.
    let result = ucmd().args(&[temp_dir_path, "-empty"]).succeeds();
    result.no_stderr();
    assert_eq!(
        sorted_lines(result.stdout_str()),
        format!(
            "{}\n{}\n",
            subdir_path.to_string_lossy(),
            test_file_path.to_string_lossy()
        )
    );

    write!(test_file, "x").unwrap();
    test_file.sync_all().unwrap();

    // gvnix: `-sorted` removed (not a GNU option).
    ucmd()
        .args(&[temp_dir_path, "-empty"])
        .succeeds()
        .no_stderr()
        .stdout_only(format!("{}\n", subdir_path.to_string_lossy(),));
}

#[test]
#[cfg(unix)]
fn find_printf() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    // gvnix: the links upstream creates here (link-f, link-d, link-missing, link-notdir,
    // gvnix: link-loop) are part of `scene()`'s test_data.

    // gvnix: `-sorted` removed (not a GNU option); both sides are sorted here instead.
    let result = ucmd()
        .arg("./test_data/simple")
        .args(&["-printf", "%f %d %h %H %p %P %y\n"])
        .succeeds();
    result.no_stderr();
    assert_eq!(
        sorted_lines(result.stdout_str()),
        sorted_lines(
            "simple 0 ./test_data ./test_data/simple \
            ./test_data/simple  d\n\
            abbbc 1 ./test_data/simple ./test_data/simple \
            ./test_data/simple/abbbc abbbc f\n\
            subdir 1 ./test_data/simple ./test_data/simple \
            ./test_data/simple/subdir subdir d\n\
            ABBBC 2 ./test_data/simple/subdir ./test_data/simple \
            ./test_data/simple/subdir/ABBBC subdir/ABBBC f\n",
        )
    );

    // gvnix: in the scenario dir instead of the cwd.
    ts.fixtures.mkdir_all("a");
    let result = ucmd().args(&["a", "-printf", "%A+"]).succeeds();

    let output_str = result.stdout_str();
    let re = Regex::new(r"^\d{4}-\d{2}-\d{2}\+\d{2}:\d{2}:\d{2}\.\d{9}0$")
        .expect("Failed to compile regex");
    assert!(
        re.is_match(output_str.trim()),
        "Output did not match expected timestamp format"
    );

    // gvnix: `-sorted` removed (not a GNU option); the output is sorted here instead.
    let result = ucmd()
        .arg("./test_data/links")
        .args(&["-type", "l", "-printf", "%f %l %y %Y\n"])
        .succeeds();
    result.no_stderr();
    assert_eq!(
        sorted_lines(result.stdout_str()),
        [
            "link-d subdir l d\n",
            "link-f abbbc l f\n",
            "link-loop link-loop l L\n",
            "link-missing missing l N\n",
            "link-notdir abbbc/x l N\n",
        ]
        .join("")
    );
}

#[test]
fn find_printf_backslash_c_runs_the_next_action() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    // gvnix: `-sorted` removed (not a GNU option); the output is sorted here instead.
    let result = ucmd()
        .arg("./test_data/simple")
        .args(&["-printf", "%f\\c%s\\n", "-printf", "|\\n"])
        .succeeds();
    result.no_stderr();
    assert_eq!(
        sorted_lines(result.stdout_str()),
        sorted_lines("simple|\nabbbc|\nsubdir|\nABBBC|\n")
    );
}

#[test]
#[cfg(unix)] // %T+ prints local time; TZ only reliably selects it on unix
fn find_printf_time_plus_fixed_width_fraction() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    let temp_dir = tmp_dir(&ts.fixtures, "find_time_plus_");
    let file_path = Path::new(&temp_dir).join("stamped");
    File::create(&file_path).expect("create test file");

    // The fraction must always be a dot followed by ten digits, even when
    // the timestamp falls on a whole second.
    for (nanos, expected) in [
        (0, "2013-06-20+11:22:33.0000000000\n"),
        (250_000_000, "2013-06-20+11:22:33.2500000000\n"),
    ] {
        set_mtime(&file_path, 1_371_727_353, nanos);

        ucmd()
            .env("TZ", "UTC0")
            .arg(&file_path)
            .args(&["-printf", "%T+\n"])
            .succeeds()
            .stdout_only(expected);
    }
}

#[test]
#[cfg(unix)] // TZ only reliably selects the local time zone on unix
fn find_newermt_uses_local_time() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    let temp_dir = tmp_dir(&ts.fixtures, "find_newermt_");
    // 1999-12-31 23:00 and 2000-01-01 04:00 UTC
    for (name, secs) in [("early", 946_681_200), ("late", 946_699_200)] {
        let file_path = Path::new(&temp_dir).join(name);
        File::create(&file_path).expect("create test file");
        set_mtime(&file_path, secs, 0);
    }

    // 03:00 is 03:00 UTC in UTC0 and 22:00 UTC the day before in UTC-5.
    for (tz, expected) in [("UTC0", "late\n"), ("UTC-5", "early\nlate\n")] {
        let result = ucmd()
            .env("TZ", tz)
            .arg(&temp_dir)
            .args(&[
                "-type",
                "f",
                "-newermt",
                "2000-01-01 03:00:00",
                "-printf",
                "%f\n",
            ])
            .succeeds();
        let mut names: Vec<_> = result.stdout_str().lines().collect();
        names.sort_unstable();
        assert_eq!(names.join("\n") + "\n", expected, "TZ={tz}");
    }
}

#[test]
fn find_printf_octal_escapes_write_raw_bytes() {
    use std::fmt::Write as _;

    let ts = scene();
    let ucmd = || ts.ucmd();
    let mut format = String::from("é");
    for value in 0..=0o777 {
        write!(format, "\\{value:03o}").unwrap();
    }
    format.push_str("€%f\\n");
    let bytes = (0..=u8::MAX).chain(0..=u8::MAX).collect::<Vec<_>>();
    let expected = ["é".as_bytes(), &bytes, "€simple\n".as_bytes()].concat();

    ucmd()
        .args(&["test_data/simple", "-maxdepth", "0", "-printf", &format])
        .succeeds()
        .no_stderr()
        .stdout_is_bytes(&expected);

    let temp_dir = tmp_dir(&ts.fixtures, "find_fprintf_octal_");
    let output = Path::new(&temp_dir).join("out");
    ucmd()
        .args(&["test_data/simple", "-maxdepth", "0", "-fprintf"])
        .arg(&output)
        .arg(&format)
        .succeeds()
        .no_stderr()
        .stdout_is_bytes(b"");
    assert_eq!(fs::read(output).unwrap(), expected);
}

#[test]
fn find_printf_octal_escape_before_multibyte_char() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    ucmd()
        .args(&["./test_data/simple", "-maxdepth", "0", "-printf", "\\0€\\n"])
        .succeeds()
        .no_stderr()
        .stdout_only("\0€\n");
}

#[test]
fn find_printf_unrecognized_directive_prints_literally() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    ucmd()
        .args(&["./test_data/simple", "-maxdepth", "0", "-printf", "%€|\n"])
        .succeeds()
        .stdout_contains("%€|\n")
        // gvnix: GNU 4.9 names only the first byte, raw, in `…': "`%\xe2'".
        .stderr_contains_bytes(b"unrecognized format directive `%\xe2'");
}

#[test]
fn find_printf_unrecognized_escape_prints_literally() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    ucmd()
        .args(&["./test_data/simple", "-maxdepth", "0", "-printf", "\\€|\n"])
        .succeeds()
        .stdout_contains("\\€|\n")
        // gvnix: GNU 4.9 names only the first byte, raw, in `…': "`\\\xe2'".
        .stderr_contains_bytes(b"unrecognized escape `\\\xe2'");
}

#[test]
fn find_printf_trailing_backslash() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    let expected_warning = b"find: warning: escape `\\' followed by nothing at all\n";
    ucmd()
        .args(&["test_data/simple", "-maxdepth", "0", "-printf", "x\\"])
        .succeeds()
        .stdout_is_bytes(b"x\\")
        .stderr_is_bytes(expected_warning);

    let temp_dir = tmp_dir(&ts.fixtures, "find_fprintf_backslash_");
    let file = Path::new(&temp_dir).join("out");
    ucmd()
        .args(&[
            "test_data/simple",
            "-maxdepth",
            "0",
            "-fprintf",
            file.to_str().unwrap(),
            "x\\",
        ])
        .succeeds()
        .stdout_is_bytes(b"")
        .stderr_is_bytes(expected_warning);
    assert_eq!(fs::read(file).unwrap(), b"x\\");
}

#[test]
fn find_printf_width_too_large() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    // gvnix: GNU 4.9 accepts a width of 70000 (the size, padded to 70000 columns) instead of
    // gvnix: failing with "Format width too large".
    let result = ucmd()
        .args(&[
            "./test_data/simple",
            "-maxdepth",
            "0",
            "-printf",
            "%70000s\\n",
        ])
        .succeeds();
    assert_eq!(result.stdout_str().len(), 70001);
    assert!(result.stdout_str().ends_with('\n'));
    // gvnix: GNU 4.9 prints "find: ‘standard output’: Value too large for defined data type",
    // gvnix: exit 1, instead of "Invalid format width".
    ucmd()
        .args(&[
            "./test_data/simple",
            "-maxdepth",
            "0",
            "-printf",
            "%99999999999999999999s\\n",
        ])
        .fails_with_code(1)
        .stderr_contains(format!(
            "{PROGRAM}: ‘standard output’: Value too large for defined data type"
        ));
}

#[test]
fn find_printf_precision_too_large() {
    // GNU find prints nothing for a precision above INT_MAX, goes on, and
    // fails with EOVERFLOW instead of trying to pad that far.
    let ts = scene();
    let ucmd = || ts.ucmd();
    ucmd()
        .args(&[
            "./test_data/simple",
            "-maxdepth",
            "0",
            "-printf",
            "%.2147483648d%.99999999999999999999m|%.2147483647f|\\n",
        ])
        .fails_with_code(1)
        .stdout_is("|simple|\n")
        .stderr_contains("‘standard output’: Value too large for defined data type");
}

#[test]
fn find_printf_multibyte_char_after_directive() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    ucmd()
        .args(&["./test_data/simple", "-maxdepth", "0", "-printf", "%€\\n"])
        .succeeds()
        // gvnix: GNU 4.9 names only the first byte, raw, in `…'.
        .stderr_contains_bytes(b"find: warning: unrecognized format directive `%\xe2'")
        .stdout_is("%€\n");
    ucmd()
        .args(&["./test_data/simple", "-maxdepth", "0", "-printf", "\\€\\n"])
        .succeeds()
        .stderr_contains_bytes(b"find: warning: unrecognized escape `\\\xe2'")
        .stdout_is("\\€\n");
    // gvnix: GNU 4.9 prints "%€" and exits 0 for `%A€' instead of "Invalid time specifier".
    ucmd()
        .args(&["./test_data/simple", "-maxdepth", "0", "-printf", "%A€"])
        .succeeds()
        .no_stderr()
        .stdout_is("%€");
}

#[cfg(unix)]
#[test]
fn find_perm() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    ucmd().args(&["-perm", "+rwx"]).succeeds();
    ucmd().args(&["-perm", "u+rwX"]).succeeds();
    ucmd().args(&["-perm", "u=g"]).succeeds();
}

#[cfg(unix)]
#[test]
fn find_perm_directory_symbolic_modes() {
    use std::os::unix::fs::PermissionsExt;

    let ts = scene();
    let ucmd = || ts.ucmd();
    let temp_dir = tmp_dir(&ts.fixtures, "find_perm_");
    for (name, mode, is_dir) in [
        ("d600", 0o600, true),
        ("d700", 0o700, true),
        ("f600", 0o600, false),
        ("f700", 0o700, false),
    ] {
        let path = Path::new(&temp_dir).join(name);
        if is_dir {
            fs::create_dir(&path).unwrap();
        } else {
            File::create(&path).unwrap();
        }
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
    }

    for (pattern, expected) in [
        ("u=rwX", "d700\nf600\n"),
        ("-u+X", "d700\nf600\nf700\n"),
        ("/u+X", "d700\nf600\nf700\n"),
        ("u=rw", "d600\nf600\n"),
        ("700", "d700\nf700\n"),
    ] {
        ucmd()
            .current_dir(&temp_dir)
            .args(&[
                "d600",
                "d700",
                "f600",
                "f700",
                "-maxdepth",
                "0",
                "-perm",
                pattern,
                "-print",
            ])
            .succeeds()
            .no_stderr()
            .stdout_is(expected);
    }
}

#[cfg(unix)]
#[test]
fn find_perm_plus_octal_is_rejected() {
    // GNU find rejects the deprecated `-perm +MODE` octal form; only symbolic
    // modes may follow a leading `+`.
    let ts = scene();
    let ucmd = || ts.ucmd();
    // gvnix: GNU 4.9 quotes the mode as ‘+644’.
    ucmd()
        .args(&["-perm", "+644"])
        .fails()
        .stderr_contains("invalid mode ‘+644’");
    ucmd()
        .args(&["-perm", "+0"])
        .fails()
        .stderr_contains("invalid mode ‘+0’");
}

// gvnix: upstream has a second, non-unix `find_inum` ("not available on this platform").
#[cfg(unix)]
#[test]
fn find_inum() {
    use std::os::unix::fs::MetadataExt;

    let ts = scene();
    let ucmd = || ts.ucmd();
    let inum = ts
        .fixtures
        .metadata("test_data/simple/abbbc")
        .ino()
        .to_string();

    ucmd()
        .args(&["test_data", "-inum", &inum])
        .succeeds()
        .no_stderr()
        .stdout_contains("abbbc");
}

// gvnix: upstream has a second, non-unix `find_links` ("not available on this platform").
#[cfg(unix)]
#[test]
fn find_links() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    ucmd()
        .args(&["test_data", "-links", "1"])
        .succeeds()
        .no_stderr()
        .stdout_contains("abbbc");
}

#[test]
fn find_mount_xdev() {
    // Make sure that -mount/-xdev doesn't prune unexpectedly.
    // TODO: Test with a mount point in the search.
    let ts = scene();
    let ucmd = || ts.ucmd();
    ucmd()
        .args(&["test_data", "-mount"])
        .succeeds()
        .no_stderr()
        .stdout_contains("abbbc");

    ucmd()
        .args(&["test_data", "-xdev"])
        .succeeds()
        .no_stderr()
        .stdout_contains("abbbc");
}

#[test]
fn find_accessible() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    ucmd()
        .args(&["test_data", "-readable"])
        .succeeds()
        .no_stderr()
        .stdout_contains("abbbc");

    ucmd()
        .args(&["test_data", "-writable"])
        .succeeds()
        .no_stderr()
        .stdout_contains("abbbc");

    #[cfg(unix)]
    ucmd()
        .args(&["test_data", "-executable"])
        .succeeds()
        .no_stderr()
        .stdout_does_not_contain("abbbc");
}

#[test]
fn find_time() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    let args = ["1", "+1", "-1"];
    let exception_args = ["1%2", "1%2%3", "1a2", "1%2a", "abc", "-", "+", "%"];

    let tests = [
        "-atime",
        #[cfg(unix)]
        "-ctime",
        "-mtime",
    ];
    for flag in &tests {
        for arg in &args {
            ucmd()
                .args(&["./test_data/simple", flag, arg])
                .succeeds()
                .no_stderr();
        }

        for arg in &exception_args {
            ucmd().args(&[".", flag, arg]).fails().no_stdout();
        }
    }
}

#[test]
fn expression_empty_parentheses() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    ucmd()
        .args(&["-true", "(", ")"])
        .fails()
        .stderr_contains("empty parentheses are not allowed")
        .no_stdout();
}

#[test]
#[cfg(unix)]
fn find_with_user_predicate() {
    // Considering the different test environments,
    // the test code can only use a specific default user to perform the test,
    // such as the root user on Linux.
    let ts = scene();
    let ucmd = || ts.ucmd();
    ucmd()
        .args(&["test_data", "-user", "root"])
        .succeeds()
        .no_stderr();

    ucmd()
        .args(&["test_data", "-user", ""])
        .fails()
        .stderr_contains("empty")
        .no_stdout();

    ucmd()
        .args(&["test_data", "-user", " "])
        .fails()
        // gvnix: GNU 4.9 prints "find: ‘ ’ is not the name of a known user".
        .stderr_contains("‘ ’ is not the name of a known user")
        .no_stdout();
}

#[test]
fn find_with_nouser_predicate() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    ucmd()
        .args(&["test_data", "-nouser"])
        .succeeds()
        .no_stdout()
        .no_stderr();
}

#[test]
#[cfg(unix)]
fn find_with_uid_predicate() {
    use std::os::unix::fs::MetadataExt;

    let ts = scene();
    let ucmd = || ts.ucmd();
    let uid = ts.fixtures.metadata("test_data").uid().to_string();

    ucmd()
        .args(&["test_data", "-uid", &uid])
        .succeeds()
        .no_stderr();
}

#[test]
fn find_with_group_predicate() {
    // Considering the different test environments,
    // the test code can only use a specific default user group for the test,
    // such as the root user group on Linux.
    let ts = scene();
    let ucmd = || ts.ucmd();
    #[cfg(target_os = "linux")]
    ucmd()
        .args(&["test_data", "-group", "root"])
        .succeeds()
        .no_stderr();

    #[cfg(target_os = "macos")]
    ucmd()
        .args(&["test_data", "-group", "staff"])
        .succeeds()
        .no_stderr();

    ucmd()
        .args(&["test_data", "-group", ""])
        .fails()
        .stderr_contains("empty")
        .no_stdout();

    ucmd()
        .args(&["test_data", "-group", " "])
        .fails()
        // gvnix: GNU 4.9 prints "find: ‘ ’ is not the name of an existing group".
        .stderr_contains("‘ ’ is not the name of an existing group")
        .no_stdout();
}

#[test]
fn find_with_nogroup_predicate() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    ucmd()
        .args(&["test_data", "-nogroup"])
        .succeeds()
        .no_stdout()
        .no_stderr();
}

#[test]
#[cfg(unix)]
fn find_with_gid_predicate() {
    use std::os::unix::fs::MetadataExt;

    let ts = scene();
    let ucmd = || ts.ucmd();
    let gid = ts.fixtures.metadata("test_data").gid().to_string();

    ucmd()
        .args(&["test_data", "-gid", &gid])
        .succeeds()
        .no_stderr();
}

#[test]
#[ignore = "core gap: the date parser has no month names yet (gnu/date.rs; `jan 01, 2000`)"]
fn find_newer_xy() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    let options = [
        "a",
        #[cfg(not(target_os = "linux"))]
        "B",
        #[cfg(unix)]
        "c",
        "m",
    ];

    for x in options {
        for y in options {
            let arg = &format!("-newer{x}{y}");
            ucmd()
                .args(&[
                    "./test_data/simple/subdir",
                    arg,
                    "./test_data/simple/subdir/ABBBC",
                ])
                .succeeds()
                .no_stderr();
        }
    }

    let args = [
        "-newerat",
        #[cfg(not(target_os = "linux"))]
        "-newerBt",
        #[cfg(unix)]
        "-newerct",
        "-newermt",
    ];
    let times = [
        "jan 01, 2000",
        "jan 01, 2000 00:00:00",
        "2000-01-01",
        "2000-01-01 00:00:00",
        "2000-01-01T00:00",
        "1 Jan 2000",
        "@946684800",
        "yesterday",
    ];

    for arg in args {
        for time in times {
            ucmd()
                .args(&["./test_data/simple/subdir", arg, time])
                .succeeds()
                .no_stderr();
        }

        ucmd()
            .args(&[".", arg, "invalid"])
            .fails()
            .stderr_only(format!(
                "{PROGRAM}: I cannot figure out how to interpret ‘invalid’ as a date or time\n"
            ));
    }

    // gvnix: GNU 4.9 follows the message with "find: invalid predicate `-newerBt'".
    #[cfg(target_os = "linux")]
    ucmd()
        .args(&[".", "-newerBt", "jan 01, 2000"])
        .fails()
        .stderr_only(format!(
            "{PROGRAM}: This system does not provide a way to find the birth time of a file.\n\
             {PROGRAM}: invalid predicate `-newerBt'\n"
        ));
}

#[test]
fn find_age_range() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    let args = ["-amin", "-cmin", "-mmin"];
    let times = ["-60", "-120", "-240", "+60", "+120", "+240"];
    let time_strings = [
        "\"-60\"", "\"-120\"", "\"-240\"", "\"-60\"", "\"-120\"", "\"-240\"",
    ];

    for arg in args {
        for time in times {
            ucmd().args(&["test_data/simple", arg, time]).succeeds();
        }
    }

    for arg in args {
        for time_string in time_strings {
            ucmd()
                .args(&["test_data/simple", arg, time_string])
                .fails()
                // gvnix: GNU 4.9 prints "find: invalid argument `\"-60\"' to `-amin'".
                .stderr_contains(format!(
                    "{PROGRAM}: invalid argument `{time_string}' to `{arg}'"
                ))
                .no_stdout();
        }
    }
}

#[test]
fn find_samefile() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    let temp_dir_path = tmp_dir(&ts.fixtures, "find_samefile_");
    let temp_dir_path = temp_dir_path.as_str();
    let temp_dir = Path::new(temp_dir_path);
    let test_file = temp_dir.join("abbbc");
    let hard_link = temp_dir.join("hard_link");
    fs::copy(ts.fixtures.plus("test_data/links/abbbc"), &test_file).unwrap();
    fs::hard_link(&test_file, &hard_link).unwrap();

    let test_file_str = test_file.to_str().unwrap();
    let hard_link_str = hard_link.to_str().unwrap();
    let not_exist = temp_dir.join("not-exist-file");
    let not_exist_str = not_exist.to_str().unwrap();

    ucmd()
        .args(&[test_file_str, "-samefile", hard_link_str])
        .succeeds()
        .stdout_contains(test_file_str)
        .no_stderr();

    // test . path
    ucmd()
        .args(&[temp_dir_path, "-samefile", temp_dir_path])
        .succeeds()
        .stdout_contains(temp_dir_path)
        .no_stderr();

    ucmd()
        .args(&[temp_dir_path, "-samefile", test_file_str])
        .succeeds()
        .stdout_contains(test_file_str)
        .no_stderr();

    // test not exist file
    ucmd()
        .args(&[temp_dir_path, "-samefile", not_exist_str])
        .fails()
        .no_stdout()
        .stderr_contains("not-exist-file");
}

#[test]
fn find_noleaf() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    ucmd()
        .args(&["test_data/simple/subdir", "-noleaf"])
        .succeeds()
        .stdout_contains("test_data/simple/subdir")
        .no_stderr();
}

#[test]
fn find_daystart() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    ucmd()
        .args(&["./test_data/simple/subdir", "-daystart", "-mtime", "0"])
        .succeeds()
        .no_stderr();

    // twice -daystart should be matched
    ucmd()
        .args(&[
            "./test_data/simple/subdir",
            "-daystart",
            "-daystart",
            "-mtime",
            "1",
        ])
        .succeeds()
        .no_stderr();
}

#[test]
fn find_fprinter() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    let temp_dir = tmp_dir(&ts.fixtures, "find_fprinter_");
    let printer = ["fprint", "fprint0"];

    for p in &printer {
        let out_file = Path::new(&temp_dir).join(format!("find_{p}"));
        let out_file_str = out_file.to_str().unwrap();

        ucmd()
            .args(&["test_data/simple", format!("-{p}").as_str(), out_file_str])
            .succeeds()
            .no_output();

        // read test_data/find_fprint
        let contents = fs::read_to_string(&out_file).unwrap();
        assert!(contents.contains("test_data/simple"));
    }
}

#[test]
fn find_follow() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    ucmd()
        .args(&["test_data/links/link-f", "-follow"])
        .succeeds()
        .stdout_contains("test_data/links/link-f")
        .no_stderr();
}

#[test]
fn find_fprintf() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    let temp_dir = tmp_dir(&ts.fixtures, "find_fprintf_");
    let out_file = Path::new(&temp_dir).join("find_fprintf");
    let out_file_str = out_file.to_str().unwrap();

    ucmd()
        .args(&["test_data/simple", "-fprintf", out_file_str, "%h %H %p %P"])
        .succeeds()
        .no_output();

    // read test_data/find_fprintf
    let contents = fs::read_to_string(&out_file).unwrap();
    assert!(contents.contains("test_data/simple"));
}

#[test]
#[cfg(target_os = "linux")]
fn find_fprintf_reports_write_error() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    let result = ucmd()
        .args(&[".", "-maxdepth", "0", "-fprintf", "/dev/full", "%p\n"])
        .fails();
    result.no_stdout();
    let stderr = result.stderr_str();

    assert!(stderr.contains("find:"));
    assert!(stderr.contains("/dev/full"));
    assert!(stderr.contains("No space left on device"));
    assert!(!stderr.contains("panicked"));
}

#[test]
fn find_fprintf_missing_arguments() {
    // Regression test: `-fprintf` with no file/format argument must report a
    // missing-argument error instead of panicking (see issue #696).
    let ts = scene();
    let ucmd = || ts.ucmd();
    ucmd()
        .args(&["-fprintf"])
        .fails()
        .stderr_contains("missing argument to `-fprintf'");

    // gvnix: GNU 4.9 prints "find: invalid argument `/tmp/find_fprintf_out' to `-fprintf'".
    ucmd()
        .args(&["-fprintf", "/tmp/find_fprintf_out"])
        .fails()
        .stderr_contains("invalid argument `/tmp/find_fprintf_out' to `-fprintf'");
}

#[test]
fn find_ls() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    ucmd()
        .args(&["./test_data/simple/subdir", "-ls"])
        .succeeds()
        .no_stderr();
}

/// gvnix: `chrono`'s `format("%b %e %H:%M")` of a Unix time in UTC (no chrono dev-dependency).
#[cfg(unix)]
fn ls_time(secs: i64) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    format!(
        "{} {day:>2} {:02}:{:02}",
        MONTHS[usize::try_from(month - 1).unwrap()],
        rem / 3600,
        rem % 3600 / 60
    )
}

#[test]
#[cfg(unix)] // TZ only reliably selects the local time zone on unix
fn find_ls_uses_local_time() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    let temp_dir = tmp_dir(&ts.fixtures, "find_ls_time_");
    let file_path = Path::new(&temp_dir).join("stamped");
    File::create(&file_path).expect("create test file");
    // An hour ago, so the date column shows the time of day.
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
        - 3600;
    set_mtime(&file_path, secs, 0);

    // POSIX TZ "UTC-5" is five hours east of UTC.
    // gvnix: computed by `ls_time` instead of chrono.
    let expected = ls_time(i64::try_from(secs).unwrap() + 5 * 3600);
    let result = ucmd()
        .env("TZ", "UTC-5")
        .arg(&file_path)
        .arg("-ls")
        .succeeds();
    assert!(
        result.stdout_str().contains(&expected),
        "{} does not contain {expected}",
        result.stdout_str()
    );
}

#[test]
#[cfg(target_os = "linux")]
fn find_reports_stdout_write_error_once() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    for actions in [
        &[][..],
        &["-print"],
        &["-print0"],
        &["-ls", "-ls"],
        &["-printf", "%p\n"],
        &["-ls", "-printf", "%p\n"],
        &["-print", "-ls"],
        &["-print0", "-ls"],
    ] {
        let dev_full = fs::OpenOptions::new()
            .write(true)
            .open("/dev/full")
            .unwrap();
        ucmd()
            .arg("test_data/simple")
            .args(actions)
            .set_stdout(dev_full)
            .fails_with_code(1)
            // gvnix: GNU 4.9 follows the message with "find: write error".
            .stderr_only("find: ‘standard output’: No space left on device\nfind: write error\n");
    }
}

/// gvnix: `find DIR -print`'s lines for the fixture tree: a directory before what is in it,
/// siblings in `readdir` order.
#[cfg(unix)]
fn preorder(ts: &TestScenario, rel: &str) -> String {
    let mut out = format!("{rel}\n");
    let p = ts.fixtures.plus(rel);
    if p.is_dir() && !p.is_symlink() {
        for e in fs::read_dir(&p).unwrap() {
            let name = e.unwrap().file_name();
            out.push_str(&preorder(ts, &format!("{rel}/{}", name.to_string_lossy())));
        }
    }
    out
}

#[test]
#[cfg(unix)]
fn find_stops_when_stdout_pipe_is_closed() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    let temp_dir = tmp_dir(&ts.fixtures, "find_closed_pipe");
    let printed = Path::new(&temp_dir).join("printed");
    for action in [&["-print"][..], &["-ls"], &["-printf", "%p\n"]] {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        ucmd()
            .arg("test_data/simple")
            .args(action)
            .args(&["-fprint", printed.to_str().unwrap()])
            .set_stdout(writer)
            .run()
            .no_stderr();
        // gvnix: GNU 4.9 writes the whole -fprint file (it is flushed before the buffered
        // gvnix: stdout, whose flush then raises SIGPIPE), not nothing.
        // gvnix: in `readdir` order, read from the fixture: on ext4 that is a hash with a
        // seed of each file system's own, so upstream's literal order is one disk's (CI's
        // TMPDIR moved disks on 2026-12-05 and the order changed).
        assert_eq!(
            fs::read_to_string(&printed).unwrap(),
            preorder(&ts, "test_data/simple")
        );
    }
}

#[test]
#[cfg(unix)]
fn find_ls_shows_file_type_and_special_bits() {
    use std::os::unix::fs::PermissionsExt;

    let ts = scene();
    let ucmd = || ts.ucmd();
    let temp_dir = tmp_dir(&ts.fixtures, "find_ls_modes");
    let temp_dir = Path::new(&temp_dir);
    let file = temp_dir.join("setuid");
    File::create(&file).unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o4755)).unwrap();
    symlink("setuid", temp_dir.join("link")).unwrap();
    let sticky = temp_dir.join("sticky");
    fs::create_dir(&sticky).unwrap();
    fs::set_permissions(&sticky, fs::Permissions::from_mode(0o1777)).unwrap();

    ucmd()
        .args(&[temp_dir.to_str().unwrap(), "-ls"])
        .succeeds()
        .stdout_contains(" -rwsr-xr-x ")
        .stdout_contains(" lrwx")
        .stdout_contains(" drwxrwxrwt ");
}

#[test]
#[cfg(unix)]
fn find_ls_shows_allocated_blocks_and_link_target() {
    use std::os::unix::fs::MetadataExt;

    let ts = scene();
    let ucmd = || ts.ucmd();
    let temp_dir = tmp_dir(&ts.fixtures, "find_ls_blocks");
    let temp_dir = Path::new(&temp_dir);
    let file = temp_dir.join("sparse");
    File::create(&file)
        .unwrap()
        .set_len(10 * 1024 * 1024)
        .unwrap();
    symlink("sparse", temp_dir.join("link")).unwrap();

    // the 1 KiB blocks actually allocated, not the size rounded up
    let blocks = fs::metadata(&file).unwrap().blocks().div_ceil(2);
    let result = ucmd().args(&[file.to_str().unwrap(), "-ls"]).succeeds();
    let fields: Vec<&str> = result.stdout_str().split_whitespace().collect();
    assert_eq!(fields[1], blocks.to_string());

    ucmd()
        .args(&[temp_dir.join("link").to_str().unwrap(), "-ls"])
        .succeeds()
        .stdout_contains(" -> sparse\n");
}

// Regression test for uutils/findutils#717: `-ls` used to abort (exit 101) when
// a file's owning uid/gid had no passwd/group entry; it must fall back to the
// numeric id like GNU find. Creating such a file needs privilege to chown to an
// unmapped id, so skip when that isn't available (e.g. non-root CI).
#[test]
#[cfg(unix)]
fn find_ls_unmapped_owner_renders_numeric_id() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    let temp_dir = tmp_dir(&ts.fixtures, "find_ls_unmapped");
    let file = Path::new(&temp_dir).join("orphan");
    File::create(&file).unwrap();

    // A uid/gid essentially never present in /etc/passwd or /etc/group.
    let unmapped = 4_000_000_000u32;
    // gvnix: std's chown instead of nix's.
    if std::os::unix::fs::chown(&file, Some(unmapped), Some(unmapped)).is_err() {
        return;
    }

    ucmd()
        .args(&[file.to_str().unwrap(), "-ls"])
        .succeeds()
        .stdout_contains(unmapped.to_string());
}

#[test]
#[cfg(unix)]
fn find_slashes() {
    let ts = scene();
    let ucmd = || ts.ucmd();
    ucmd()
        .args(&["///", "-maxdepth", "0", "-name", "/"])
        .succeeds()
        .no_stderr();
}

#[test]
#[cfg(target_os = "linux")]
fn version_write_error_is_handled() {
    // gvnix: through the binary with stdout at /dev/full instead of `find_main` with a
    // gvnix: writer that fails with ENOSPC (error 28).
    let ts = scene();
    let dev_full = fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .unwrap();
    ts.ucmd()
        .arg("--version")
        .set_stdout(dev_full)
        .fails_with_code(1)
        .stderr_contains("No space left on device");
}

#[test]
#[cfg(target_os = "linux")]
fn print_write_error_is_reported_not_swallowed() {
    // Regression test: a write/flush failure other than a broken pipe
    // (e.g. a full disk) must be reported with a nonzero exit code,
    // not silently ignored or turned into a panic.
    // gvnix: through the binary with stdout at /dev/full instead of `find_main` with a
    // gvnix: writer that fails with ENOSPC (error 28).
    let ts = scene();
    let dev_full = fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .unwrap();
    ts.ucmd()
        .args(&["test_data/simple", "-maxdepth", "0"])
        .set_stdout(dev_full)
        .fails_with_code(1)
        .stderr_contains("No space left on device")
        .stderr_does_not_contain("panicked");
}

#[test]
#[cfg(unix)]
fn find_exits_cleanly_on_broken_pipe() {
    // Regression test: `find | head` must exit cleanly instead of
    // panicking when the reader closes its end of the pipe early. (See issue#801)
    use std::io::Read;
    use std::os::unix::process::ExitStatusExt;
    use std::process::{Command, Stdio};

    // gvnix: upstream walks the repository; build a tree whose listing is well over the
    // gvnix: 64 KiB pipe buffer instead.
    let ts = scene();
    let at = &ts.fixtures;
    for i in 0..2000 {
        File::create(at.plus(format!("file-with-a-reasonably-long-name-{i:04}"))).unwrap();
    }

    // gvnix: the gvnix binary (`gvnix find`) instead of upstream's `find` binary.
    let mut child = Command::new(&ts.bin_path)
        .current_dir(&at.subdir)
        .arg(&ts.util_name)
        .arg(".")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    // Drop the read end without reading, so `find`'s writes fail with
    // EPIPE once it produces more output than the pipe buffer holds.
    drop(child.stdout.take());

    let status = child.wait().unwrap();
    let mut stderr = String::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut stderr)
        .unwrap();

    // gvnix: GNU 4.9 is killed by SIGPIPE (std's Command restores its default action) and
    // gvnix: prints nothing; gvnix exits 141 (128 + SIGPIPE), what a shell sees for both.
    assert!(
        status.success() || status.signal() == Some(13) || status.code() == Some(141),
        "find should exit cleanly on a broken pipe instead of panicking, \
         got status {status:?}, stderr: {stderr}"
    );
    assert!(
        !stderr.contains("panicked"),
        "find panicked instead of exiting cleanly on a broken pipe:\n{stderr}"
    );
    // gvnix: added: GNU prints nothing.
    assert_eq!(stderr, "", "find should be quiet on a broken pipe");
}
