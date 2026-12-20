// upstream: tests/by-util/test_chmod.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2). Every test of that file appears
//! here under its upstream name, except the ones listed under "Excluded upstream tests"
//! in UPSTREAM.md with the reason. Run with `cargo xtask uutils-tests chmod`.
//!
//! The ports are verbatim except for the imports (`uutests` → `gvnix_test`, `uucore` →
//! the standard library) and the places where upstream's expectation is not the pinned
//! GNU's. Each such place is marked `// gvnix:` with the measured reference behaviour
//! (`cargo xtask gnu-run chmod -- …`), and the list is in UPSTREAM.md. The tests that
//! use `-H`, `-L`, `-P`, `--dereference` or `--no-dereference` keep only their
//! in-scope rows: GNU's `chmod` has no such option (its `long_options` table,
//! `src/chmod.c:100-111`, is the whole set).

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

#![allow(clippy::unreadable_literal, clippy::too_many_lines)]

use gvnix_test::at_and_ucmd;
use gvnix_test::new_ucmd;
#[allow(unused_imports)]
use gvnix_test::util::TestScenario;
#[allow(unused_imports)]
use gvnix_test::util_name;
use std::fs::{OpenOptions, Permissions, metadata, set_permissions};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};

static TEST_FILE: &str = "file";
static REFERENCE_FILE: &str = "reference";
static REFERENCE_PERMS: u32 = 0o247;

struct TestCase {
    args: Vec<&'static str>,
    before: u32,
    after: u32,
    /// `UCommand::umask` takes the platform's `mode_t`; `uucore` is not a dependency of
    /// our own (04 §1), so the type is named here as `gvnix_test` uses it.
    umask: Option<u32>,
}

fn make_file(file: &str, mode: u32) {
    OpenOptions::new()
        .mode(mode)
        .create(true)
        .write(true)
        .open(file)
        .unwrap();
    let mut perms = metadata(file).unwrap().permissions();
    perms.set_mode(mode);
    set_permissions(file, perms).unwrap();
}

fn run_single_test(
    test: &TestCase,
    at: &gvnix_test::util::AtPath,
    mut ucmd: gvnix_test::util::UCommand,
) {
    make_file(&at.plus_as_string(TEST_FILE), test.before);
    let perms = at.metadata(TEST_FILE).permissions().mode();

    assert_eq!(
        perms, test.before,
        "{}: expected: {:o} got: {perms:o}",
        "setting permissions on test files before actual test run failed", test.after
    );

    for arg in &test.args {
        ucmd.arg(arg);
        if let Some(umask) = test.umask {
            ucmd.umask(umask);
        }
    }
    let r = ucmd.run();
    if !r.succeeded() {
        println!("{}", r.stderr_str());
        panic!("{ucmd}: failed");
    }

    let perms = at.metadata(TEST_FILE).permissions().mode();
    assert_eq!(
        perms, test.after,
        "{ucmd}: expected: {:o} got: {perms:o}",
        test.after
    );
}

fn run_tests(tests: Vec<TestCase>) {
    for test in tests {
        let (at, ucmd) = at_and_ucmd!();
        run_single_test(&test, &at, ucmd);
    }
}

#[test]
fn test_chmod_octal() {
    // gvnix: all nine rows as upstream wrote them. The last six are the `[-+=][0-7]+`
    // form of GNU's `--help` (`mode_compile`, and measured here against the reference:
    // `cargo xtask gnu-run chmod -- -7 input`); the core parses it since api-0.55, so
    // they are ported as written rather than as a pinned difference.
    let tests = vec![
        TestCase {
            args: vec!["0700", TEST_FILE],
            before: 0o100000,
            after: 0o100700,
            umask: None,
        },
        TestCase {
            args: vec!["0070", TEST_FILE],
            before: 0o100000,
            after: 0o100070,
            umask: None,
        },
        TestCase {
            args: vec!["0007", TEST_FILE],
            before: 0o100000,
            after: 0o100007,
            umask: None,
        },
        TestCase {
            args: vec!["-0700", TEST_FILE],
            before: 0o100700,
            after: 0o100000,
            umask: None,
        },
        TestCase {
            args: vec!["-0070", TEST_FILE],
            before: 0o100060,
            after: 0o100000,
            umask: None,
        },
        TestCase {
            args: vec!["-0007", TEST_FILE],
            before: 0o100001,
            after: 0o100000,
            umask: None,
        },
        TestCase {
            args: vec!["+0100", TEST_FILE],
            before: 0o100600,
            after: 0o100700,
            umask: None,
        },
        TestCase {
            args: vec!["+0020", TEST_FILE],
            before: 0o100050,
            after: 0o100070,
            umask: None,
        },
        TestCase {
            args: vec!["+0004", TEST_FILE],
            before: 0o100003,
            after: 0o100007,
            umask: None,
        },
    ];
    run_tests(tests);
}

#[test]
fn test_chmod_ugoa() {
    let tests = vec![
        TestCase {
            args: vec!["u=rwx", TEST_FILE],
            before: 0o100000,
            after: 0o100700,
            umask: Some(0),
        },
        TestCase {
            args: vec!["g=rwx", TEST_FILE],
            before: 0o100000,
            after: 0o100070,
            umask: Some(0),
        },
        TestCase {
            args: vec!["o=rwx", TEST_FILE],
            before: 0o100000,
            after: 0o100007,
            umask: Some(0),
        },
        TestCase {
            args: vec!["a=rwx", TEST_FILE],
            before: 0o100000,
            after: 0o100777,
            umask: Some(0),
        },
        TestCase {
            args: vec!["-r", TEST_FILE],
            before: 0o100777,
            after: 0o100333,
            umask: Some(0),
        },
        TestCase {
            args: vec!["-w", TEST_FILE],
            before: 0o100777,
            after: 0o100555,
            umask: Some(0),
        },
        TestCase {
            args: vec!["-x", TEST_FILE],
            before: 0o100777,
            after: 0o100666,
            umask: Some(0),
        },
    ];
    run_tests(tests);

    let tests = vec![
        TestCase {
            args: vec!["u=rwx", TEST_FILE],
            before: 0o100000,
            after: 0o100700,
            umask: Some(0o022),
        },
        TestCase {
            args: vec!["g=rwx", TEST_FILE],
            before: 0o100000,
            after: 0o100070,
            umask: Some(0o022),
        },
        TestCase {
            args: vec!["o=rwx", TEST_FILE],
            before: 0o100000,
            after: 0o100007,
            umask: Some(0o022),
        },
        TestCase {
            args: vec!["a=rwx", TEST_FILE],
            before: 0o100000,
            after: 0o100777,
            umask: Some(0o022),
        },
        TestCase {
            args: vec!["+rw", TEST_FILE],
            before: 0o100000,
            after: 0o100644,
            umask: Some(0o022),
        },
        TestCase {
            args: vec!["=rwx", TEST_FILE],
            before: 0o100000,
            after: 0o100755,
            umask: Some(0o022),
        },
        TestCase {
            args: vec!["-x", TEST_FILE],
            before: 0o100777,
            after: 0o100666,
            umask: Some(0o022),
        },
    ];
    run_tests(tests);
}

#[test]
fn test_chmod_error_permissions() {
    // check that we print an error if umask prevents us from removing a permission
    let (at, mut ucmd) = at_and_ucmd!();

    at.touch("file");
    set_permissions(at.plus("file"), Permissions::from_mode(0o777)).unwrap();

    ucmd.args(&["-w", "file"])
        .umask(0o022)
        .fails_with_code(1)
        .stderr_is(
            // spell-checker:disable-next-line
            "chmod: file: new permissions are r-xrwxrwx, not r-xr-xr-x\n",
        );
    assert_eq!(
        metadata(at.plus("file")).unwrap().permissions().mode(),
        0o100_577
    );
}

/// Not an upstream test: the note a verbose run prints for the same file that
/// `test_chmod_error_permissions` diagnoses. The reference calls `describe_change` before
/// the umask diagnosis (`src/chmod.c:291-300`, then `302-324`), so the line stays
/// `mode of … changed from …` — the diagnosis only sets `ch.status = CH_FAILED`, which
/// affects the exit status, not what was already printed. Both sides measured in the
/// reference container under `umask 022` with a `0777` file, stdout and stderr captured
/// apart and merged.
#[test]
fn test_chmod_umask_surprise_keeps_the_verbose_note() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.touch("file");
    set_permissions(at.plus("file"), Permissions::from_mode(0o777)).unwrap();
    ucmd.args(&["-v", "-w", "file"])
        .umask(0o022)
        .fails_with_code(1)
        .stdout_is("mode of 'file' changed from 0777 (rwxrwxrwx) to 0577 (r-xrwxrwx)\n")
        .stderr_is(
            // spell-checker:disable-next-line
            "chmod: file: new permissions are r-xrwxrwx, not r-xr-xr-x\n",
        );
    assert_eq!(
        metadata(at.plus("file")).unwrap().permissions().mode(),
        0o100_577
    );
}

#[test]
fn test_chmod_permissions_too_large() {
    let scenario = TestScenario::new(util_name!());
    let at = &scenario.fixtures;

    at.touch("file");

    // gvnix: upstream has its own message for an octal mode above 0o7777. The reference
    // answers with its invalid-mode message and the "Try" line, exit 1 (measured:
    // `cargo xtask gnu-run chmod -- 10777 file`), which is what `parse()` produces.
    let too_large =
        |m: &str| format!("chmod: invalid mode: ‘{m}’\nTry 'chmod --help' for more information.\n");
    scenario
        .ucmd()
        .args(&["10777", "file"])
        .fails_with_code(1)
        .stderr_is(too_large("10777"));
    // test around the boundary of the acceptable octal mode
    scenario
        .ucmd()
        .args(&["10000", "file"])
        .fails_with_code(1)
        .stderr_is(too_large("10000"));
    at.mkdir("dir");
    scenario.ucmd().args(&["7777", "dir"]).succeeds();
}

#[test]
fn test_chmod_ugo_copy() {
    let tests = vec![
        TestCase {
            args: vec!["u=g", TEST_FILE],
            before: 0o100070,
            after: 0o100770,
            umask: None,
        },
        TestCase {
            args: vec!["g=o", TEST_FILE],
            before: 0o100005,
            after: 0o100055,
            umask: None,
        },
        TestCase {
            args: vec!["o=u", TEST_FILE],
            before: 0o100200,
            after: 0o100202,
            umask: None,
        },
        TestCase {
            args: vec!["u-g", TEST_FILE],
            before: 0o100710,
            after: 0o100610,
            umask: None,
        },
        TestCase {
            args: vec!["u+g", TEST_FILE],
            before: 0o100250,
            after: 0o100750,
            umask: None,
        },
    ];
    run_tests(tests);
}

#[test]
fn test_chmod_many_options() {
    let tests = vec![TestCase {
        args: vec!["-r,a+w", TEST_FILE],
        before: 0o100444,
        after: 0o100222,
        umask: Some(0),
    }];
    run_tests(tests);
}

#[test]
fn test_chmod_reference_file() {
    let tests = [
        TestCase {
            args: vec!["--reference", REFERENCE_FILE, TEST_FILE],
            before: 0o100070,
            after: 0o100247,
            umask: None,
        },
        TestCase {
            // gvnix: with `--reference`, glibc takes the mode-shaped word as RFILE, so
            // `a-w` is a *file* operand and `TEST_FILE` is the mode (measured:
            // `chmod a-w --reference ref file` reports `cannot access 'a-w'`). Upstream's
            // second row expects it as a mode; it is exercised by the first row and by
            // `test_umask_conflict_reported_only_for_option_like_mode` below.
            args: vec!["a-w", "--reference", REFERENCE_FILE, TEST_FILE],
            before: 0o100070,
            after: 0o100247,
            umask: None,
        },
    ];
    let (at, ucmd) = at_and_ucmd!();
    make_file(&at.plus_as_string(REFERENCE_FILE), REFERENCE_PERMS);
    run_single_test(&tests[0], &at, ucmd);
}

#[test]
fn test_permission_denied() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    at.mkdir("d/");
    at.mkdir("d/no-x");
    at.mkdir("d/no-x/y");

    scene.ucmd().arg("u=rw").arg("d/no-x").succeeds();

    scene
        .ucmd()
        .arg("-R")
        .arg("o=r")
        .arg("d")
        .fails()
        .stderr_is("chmod: cannot access 'd/no-x/y': Permission denied\n");
}

#[test]
fn test_chmod_inaccessible_file_reports_permission_denied() {
    // Non-recursive chmod of a file whose metadata cannot be read because its
    // parent directory lacks search permission must report "Permission denied",
    // not "No such file or directory" (issue #9789). `Path::exists()` collapses
    // the permission error into `false`, so the fix relies on `try_exists()`.
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    at.mkdir("locked");
    make_file(&at.plus_as_string("locked/file"), 0o100_644);
    set_permissions(at.plus("locked"), Permissions::from_mode(0o000)).unwrap();

    scene
        .ucmd()
        .arg("644")
        .arg("locked/file")
        .fails()
        .stderr_is("chmod: cannot access 'locked/file': Permission denied\n");

    // Restore search permission so the fixture directory can be cleaned up.
    set_permissions(at.plus("locked"), Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn test_chmod_recursive_correct_exit_code() {
    let (at, mut ucmd) = at_and_ucmd!();

    // create 3 folders to test on
    at.mkdir("a");
    at.mkdir("a/b");
    at.mkdir("z");

    // remove read permissions for folder a so the chmod command for a/b fails
    let mut perms = at.metadata("a").permissions();
    perms.set_mode(0o000);
    set_permissions(at.plus_as_string("a"), perms).unwrap();

    // gvnix: `a` is opened for the walk *after* it has been chmodded to 0222, so the
    // reference names the failure as its own `FTS_DNR` case and, under `-v`, adds its
    // "could not be accessed" line (measured: `cargo xtask gnu-run chmod -- -R
    // --verbose a+w a z`). Upstream reports `cannot access` from its own strings.
    ucmd.arg("-R")
        .arg("--verbose")
        .arg("a+w")
        .arg("a")
        .arg("z")
        .umask(0)
        .fails()
        .stderr_is("chmod: cannot read directory 'a': Permission denied\n")
        .stdout_contains("'a' could not be accessed");
}

#[test]
fn test_chmod_hyper_recursive_directory_tree_does_not_fail() {
    let (at, mut ucmd) = at_and_ucmd!();
    let mkdir = "a/".repeat(400);

    at.mkdir_all(&mkdir);

    ucmd.arg("-R").arg("777").arg("a").succeeds();
}

#[test]
fn test_chmod_recursive() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.mkdir("a");
    at.mkdir("a/b");
    at.mkdir("a/b/c");
    at.mkdir("z");

    // create expected permissions by removing read bits and write bits to the current perms
    let a_perms_expected = (at.metadata("a").permissions().mode() & !0o444) | 0o222;
    let z_perms_expected = (at.metadata("z").permissions().mode() & !0o444) | 0o222;

    make_file(&at.plus_as_string("a/a"), 0o100444);
    make_file(&at.plus_as_string("a/b/b"), 0o100444);
    make_file(&at.plus_as_string("a/b/c/c"), 0o100444);
    make_file(&at.plus_as_string("z/y"), 0o100444);
    // gvnix: the reference's own words for a directory it cannot read (see
    // `test_chmod_recursive_correct_exit_code`; measured with the same command).
    let err_msg = "chmod: cannot read directory 'z': Permission denied\n";

    // only the permissions of folder `a` and `z` are changed
    // folder can't be read after read permission is removed
    ucmd.arg("-R")
        .arg("--verbose")
        .arg("-r,a+w")
        .arg("a")
        .arg("z")
        .umask(0)
        .fails()
        .stderr_contains(err_msg.trim_end());

    assert_eq!(at.metadata("z/y").permissions().mode(), 0o100444);
    assert_eq!(at.metadata("a/a").permissions().mode(), 0o100444);
    assert_eq!(at.metadata("a/b/b").permissions().mode(), 0o100444);
    assert_eq!(at.metadata("a/b/c/c").permissions().mode(), 0o100444);
    println!("mode {:o}", at.metadata("a").permissions().mode());
    assert_eq!(at.metadata("a").permissions().mode(), a_perms_expected);
    assert_eq!(at.metadata("z").permissions().mode(), z_perms_expected);
}

#[test]
fn test_chmod_recursive_read_permission() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.mkdir("a");
    at.mkdir("a/b");
    let mut perms = at.metadata("a/b").permissions();
    perms.set_mode(0o311);
    set_permissions(at.plus_as_string("a/b"), perms.clone()).unwrap();
    set_permissions(at.plus_as_string("a"), perms).unwrap();

    ucmd.arg("-R").arg("u+r").arg("a").succeeds();

    assert_eq!(at.metadata("a").permissions().mode(), 0o40711);
    assert_eq!(at.metadata("a/b").permissions().mode(), 0o40711);
}

#[test]
fn test_chmod_non_existing_file() {
    new_ucmd!()
        .arg("-R")
        .arg("-r,a+w")
        .arg("does-not-exist")
        .fails()
        .stderr_contains("cannot access 'does-not-exist': No such file or directory");
}

#[test]
fn test_chmod_non_existing_file_silent() {
    new_ucmd!()
        .arg("-R")
        .arg("--quiet")
        .arg("-r,a+w")
        .arg("does-not-exist")
        .fails_with_code(1)
        .no_stderr();
}

#[test]
fn test_chmod_preserve_root() {
    new_ucmd!()
        .arg("-R")
        .arg("--preserve-root")
        .arg("755")
        .arg("/")
        .fails_with_code(1)
        .stderr_contains("chmod: it is dangerous to operate recursively on '/'");
}

#[test]
fn test_chmod_preserve_root_with_paths_that_resolve_to_root() {
    // Only a bare "/" is reported as such; any other spelling of the root
    // directory is named as the user wrote it, followed by "(same as '/')".
    // "//" also checks we compare the raw operand, since Path("//") == Path("/").
    new_ucmd!()
        .arg("-R")
        .arg("--preserve-root")
        .arg("755")
        .arg("//")
        .fails_with_code(1)
        .stderr_contains("chmod: it is dangerous to operate recursively on '//' (same as '/')");
}

#[test]
fn test_chmod_recursive_reference_does_not_follow_inner_symlink() {
    // A symlink met inside the tree during `chmod -R` must not have its referent
    // touched: chmod(2) follows the link, and the target can live outside the
    // tree. GNU never follows such a link, and the --reference path has to behave
    // like the symbolic/numeric path, which already skips it.
    let (at, mut ucmd) = at_and_ucmd!();

    // A file that lives outside the tree being modified.
    at.touch("outside_target");
    at.set_mode("outside_target", 0o600);

    // The reference file carries a distinctive mode.
    at.touch("ref");
    at.set_mode("ref", 0o745);

    // The tree holds a symlink pointing at the outside file.
    at.mkdir("tree");
    at.symlink_file("outside_target", "tree/link");

    ucmd.arg("-R").arg("--reference=ref").arg("tree").succeeds();

    // The referent outside the tree keeps its mode, while the walked directory
    // still picks up the reference mode.
    assert_eq!(
        at.metadata("outside_target").permissions().mode() & 0o7777,
        0o600
    );
    assert_eq!(at.metadata("tree").permissions().mode() & 0o7777, 0o745);
}

#[test]
fn test_chmod_recursive_symlink_option_like_mode() {
    // A symlink met inside the tree during `chmod -R` must be left alone.
    // When using an option-like mode (e.g. `-w`), umask sensitivity checks
    // must not trigger for symlinks inside the tree.
    let (at, mut ucmd) = at_and_ucmd!();

    at.mkdir_all("d/sub");
    at.set_mode("d", 0o755);
    at.set_mode("d/sub", 0o755);
    at.touch("d/sub/target");
    at.set_mode("d/sub/target", 0o644);
    // Verbatim reproducer from Launchpad #2167122: ln -s target d/sub/link
    at.relative_symlink_file("target", "d/sub/link");

    ucmd.umask(0o022).arg("-R").arg("-w").arg("d").succeeds();

    assert_eq!(at.metadata("d").permissions().mode() & 0o7777, 0o555);
    assert_eq!(at.metadata("d/sub").permissions().mode() & 0o7777, 0o555);
    assert_eq!(
        at.metadata("d/sub/target").permissions().mode() & 0o7777,
        0o444
    );
}

#[test]
fn test_chmod_symlink_non_existing_file() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    let non_existing = "test_chmod_symlink_non_existing_file";
    let test_symlink = "test_chmod_symlink_non_existing_file_symlink";
    // gvnix: upstream prints a "failed to change mode" line with a made-up mode for a
    // dangling link. The reference's `-v` line is its `CH_NO_STAT` one, and the error
    // is the dangling-symlink message (measured: `cargo xtask gnu-run chmod -- 755 -v
    // <link>`); the same for `-v -f`, whose error is suppressed but whose line is not.
    let expected_stdout = &format!("'{test_symlink}' could not be accessed");
    let expected_stderr = &format!("cannot operate on dangling symlink '{test_symlink}'");

    at.symlink_file(non_existing, test_symlink);

    // this cannot succeed since the symbolic link dangles
    scene
        .ucmd()
        .arg("755")
        .arg("-v")
        .arg(test_symlink)
        .fails_with_code(1)
        .stdout_contains(expected_stdout)
        .stderr_contains(expected_stderr);

    // this should be the same than with just '-v' but without stderr
    scene
        .ucmd()
        .arg("755")
        .arg("-v")
        .arg("-f")
        .arg(test_symlink)
        .fails_with_code(1)
        .no_stderr()
        .stdout_contains(expected_stdout);

    // this should only include  the dangling symlink message
    // NOT the failure to change mode
    scene
        .ucmd()
        .arg("755")
        .arg(test_symlink)
        .fails_with_code(1)
        .no_stdout()
        .stderr_contains(expected_stderr);
}

#[test]
fn test_chmod_symlink_non_existing_file_recursive() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    let non_existing = "test_chmod_symlink_non_existing_file_recursive";
    let test_symlink = "test_chmod_symlink_non_existing_file_recursive_symlink";
    let test_directory = "test_chmod_symlink_non_existing_file_recursive_directory";

    at.mkdir(test_directory);
    at.symlink_file(non_existing, &format!("{test_directory}/{test_symlink}"));

    // this should succeed
    scene
        .ucmd()
        .arg("-R")
        .arg("755")
        .arg(test_directory)
        .succeeds()
        .no_output();

    let expected_stdout = &format!(
        // spell-checker:disable-next-line
        "mode of '{test_directory}' retained as 0755 (rwxr-xr-x)"
    );

    // '-v': this should succeed without stderr
    scene
        .ucmd()
        .arg("-R")
        .arg("-v")
        .arg("755")
        .arg(test_directory)
        .succeeds()
        .stdout_contains(expected_stdout)
        .no_stderr();

    // '-vf': this should be the same than with just '-v'
    scene
        .ucmd()
        .arg("-R")
        .arg("-v")
        .arg("-f")
        .arg("755")
        .arg(test_directory)
        .succeeds()
        .stdout_contains(expected_stdout)
        .no_stderr();
}

#[test]
fn test_chmod_keep_setgid() {
    // gvnix: upstream's whole table, `=777` and `=0777` included: the `[-+=][0-7]+` form
    // is parsed by the core since api-0.55, and with it the reference clears the special
    // bits (measured: `chmod -Rv =777 d` on a 7777 directory).
    for (from, arg, to) in [
        (0o7777, "777", 0o46777),
        (0o7777, "=777", 0o40777),
        (0o7777, "0777", 0o46777),
        (0o7777, "=0777", 0o40777),
        (0o7777, "00777", 0o40777),
        (0o2444, "a+wx", 0o42777),
        (0o2444, "a=wx", 0o42333),
        (0o1444, "g+s", 0o43444),
        (0o4444, "u-s", 0o40444),
        (0o7444, "a-s", 0o41444),
    ] {
        let (at, mut ucmd) = at_and_ucmd!();
        at.mkdir("dir");
        set_permissions(at.plus("dir"), Permissions::from_mode(from)).unwrap();
        let r = ucmd.arg(arg).arg("dir").succeeds();
        println!("{}", r.stderr_str());
        assert_eq!(at.metadata("dir").permissions().mode(), to);
    }
}

#[test]
fn test_no_operands() {
    new_ucmd!()
        .arg("777")
        .fails_with_code(1)
        .usage_error("missing operand after ‘777’");
    // gvnix: upstream's expected text is `missing operand`; the reference distinguishes
    // the two cases and names the operand that was taken as the mode (`chmod.c:529-536`,
    // measured: `cargo xtask gnu-run chmod -- 777`).
    new_ucmd!()
        .fails_with_code(1)
        .usage_error("missing operand");
}

#[test]
fn test_invalid_arg() {
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}

#[test]
fn test_mode_after_dash_dash() {
    let (at, ucmd) = at_and_ucmd!();
    run_single_test(
        &TestCase {
            args: vec!["--", "-r", TEST_FILE],
            before: 0o100_777,
            after: 0o100_333,
            umask: None,
        },
        &at,
        ucmd,
    );
}

#[test]
fn test_chmod_file_after_non_existing_file() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    at.touch(TEST_FILE);
    at.touch("file2");
    set_permissions(at.plus(TEST_FILE), Permissions::from_mode(0o664)).unwrap();
    set_permissions(at.plus("file2"), Permissions::from_mode(0o664)).unwrap();
    scene
        .ucmd()
        .arg("u+x")
        .arg("does-not-exist")
        .arg(TEST_FILE)
        .fails_with_code(1)
        .stderr_contains("chmod: cannot access 'does-not-exist': No such file or directory");

    assert_eq!(at.metadata(TEST_FILE).permissions().mode(), 0o100_764);

    scene
        .ucmd()
        .arg("u+x")
        .arg("--q")
        .arg("does-not-exist")
        .arg("file2")
        .fails_with_code(1)
        .no_stderr();
    assert_eq!(at.metadata("file2").permissions().mode(), 0o100_764);
}

#[test]
fn test_chmod_file_symlink_after_non_existing_file() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    let existing = "file";
    let test_existing_symlink = "file_symlink";

    let non_existing = "test_chmod_symlink_non_existing_file";
    let test_dangling_symlink = "test_chmod_symlink_non_existing_file_symlink";
    // gvnix: the reference's words for a dangling operand (see
    // `test_chmod_symlink_non_existing_file`, measured).
    let expected_stdout = &format!("'{test_dangling_symlink}' could not be accessed");
    let expected_stderr = &format!("cannot operate on dangling symlink '{test_dangling_symlink}'");

    at.touch(existing);
    set_permissions(at.plus(existing), Permissions::from_mode(0o664)).unwrap();
    at.symlink_file(non_existing, test_dangling_symlink);
    at.symlink_file(existing, test_existing_symlink);

    // this cannot succeed since the symbolic link dangles
    // but the metadata for the existing target should change
    scene
        .ucmd()
        .arg("u+x")
        .arg("-v")
        .arg(test_dangling_symlink)
        .arg(test_existing_symlink)
        .fails_with_code(1)
        .stdout_contains(expected_stdout)
        .stderr_contains(expected_stderr);
    assert_eq!(
        at.metadata(test_existing_symlink).permissions().mode(),
        0o100_764,
        "Expected mode: {:o}, but got: {:o}",
        0o100_764,
        at.metadata(test_existing_symlink).permissions().mode()
    );
}

#[test]
fn test_quiet_n_verbose_used_multiple_times() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    at.touch("file");
    scene
        .ucmd()
        .arg("u+x")
        .arg("--verbose")
        .arg("--verbose")
        .arg("file")
        .succeeds();
    scene
        .ucmd()
        .arg("u+x")
        .arg("--quiet")
        .arg("--quiet")
        .arg("file")
        .succeeds();
}

#[test]
fn test_changes_from_identical_reference() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    at.touch("file");
    scene
        .ucmd()
        .arg("-c")
        .arg("--reference=file")
        .arg("file")
        .succeeds()
        .no_stdout();
}

#[test]
fn test_gnu_invalid_mode() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    at.touch("file");
    scene.ucmd().arg("u+gr").arg("file").fails();
}

#[test]
fn test_gnu_options() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    at.touch("file");
    scene.ucmd().arg("-w").arg("file").succeeds();
    scene.ucmd().arg("file").arg("-w").succeeds();
    scene.ucmd().arg("-w").arg("--").arg("file").succeeds();
}

#[test]
fn test_gnu_repeating_options() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    at.touch("file");
    scene.ucmd().arg("-w").arg("-w").arg("file").succeeds();
    scene
        .ucmd()
        .arg("-w")
        .arg("-w")
        .arg("-w")
        .arg("file")
        .succeeds();
}

#[test]
fn test_gnu_special_filenames() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    let perms_before = Permissions::from_mode(0o100_640);
    let perms_after = Permissions::from_mode(0o100_440);

    make_file(&at.plus_as_string("--"), perms_before.mode());
    scene.ucmd().arg("-w").arg("--").arg("--").succeeds();
    assert_eq!(at.metadata("--").permissions(), perms_after);
    set_permissions(at.plus("--"), perms_before.clone()).unwrap();
    scene.ucmd().arg("--").arg("-w").arg("--").succeeds();
    assert_eq!(at.metadata("--").permissions(), perms_after);
    at.remove("--");

    make_file(&at.plus_as_string("-w"), perms_before.mode());
    scene.ucmd().arg("-w").arg("--").arg("-w").succeeds();
    assert_eq!(at.metadata("-w").permissions(), perms_after);
    set_permissions(at.plus("-w"), perms_before).unwrap();
    scene.ucmd().arg("--").arg("-w").arg("-w").succeeds();
    assert_eq!(at.metadata("-w").permissions(), perms_after);
}

#[test]
fn test_gnu_special_options() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    at.touch("file");
    scene.ucmd().arg("--").arg("--").arg("file").succeeds();
    scene.ucmd().arg("--").arg("--").fails();
}

/// Every row of the operand matrix from
/// <https://github.com/uutils/coreutils/issues/3147>.
#[test]
fn test_gnu_usage_matrix() {
    let matrix: &[(&[&str], &[&str])] = &[
        (&["--"], &[]),
        (&["--", "--"], &[]),
        (&["--", "--", "--", "f"], &["--", "f"]),
        (&["--", "--", "-w", "f"], &["-w", "f"]),
        (&["--", "--", "f"], &["f"]),
        (&["--", "-w"], &[]),
        (&["--", "-w", "--", "f"], &["--", "f"]),
        (&["--", "-w", "-w", "f"], &["-w", "f"]),
        (&["--", "-w", "f"], &["f"]),
        (&["--", "f"], &[]),
        (&["-w"], &[]),
        (&["-w", "--"], &[]),
        (&["-w", "--", "--", "f"], &["--", "f"]),
        (&["-w", "--", "-w", "f"], &["-w", "f"]),
        (&["-w", "--", "f"], &["f"]),
        (&["-w", "-w"], &[]),
        (&["-w", "-w", "--", "f"], &["f"]),
        (&["-w", "-w", "-w", "f"], &["f"]),
        (&["-w", "-w", "f"], &["f"]),
        (&["-w", "f"], &["f"]),
        (&["f"], &[]),
        (&["f", "--"], &[]),
        (&["f", "-w"], &["f"]),
        (&["f", "f"], &[]),
        (&["u+gr", "f"], &[]),
        (&["ug,+x", "f"], &[]),
    ];

    for (args, expected) in matrix {
        let scene = TestScenario::new(util_name!());
        let at = &scene.fixtures;
        // 0o644 has no group or other write bit, so `-w` lands on 0o444 under any umask.
        // This test is about which operands get picked, not about umask arithmetic.
        for name in ["f", "--", "-w"] {
            make_file(&at.plus_as_string(name), 0o644);
        }

        let result = scene.ucmd().arg("-v").args(args).run();
        let context = format!("chmod -v {}", args.join(" "));

        // `-v` names every operand it visits, whether or not the mode ends up changing
        // anything.
        let visited: Vec<&str> = result
            .stdout_str()
            .lines()
            .filter_map(|line| line.strip_prefix("mode of '"))
            .filter_map(|rest| rest.split('\'').next())
            .collect();
        assert_eq!(visited, *expected, "{context}: acted on the wrong operands");

        // A row that names no operand is an error (a missing or invalid mode), never a
        // silent no-op.
        assert_eq!(
            result.succeeded(),
            !expected.is_empty(),
            "{context}: unexpected exit status"
        );

        // Independently of `-v`, nothing outside the expected list may be touched. This
        // is what catches an implementation that mistakes the file named `--` for a
        // separator.
        for name in ["f", "--", "-w"] {
            if !expected.contains(&name) {
                assert_eq!(
                    at.metadata(name).permissions().mode() & 0o7777,
                    0o644,
                    "{context}: {name} should have been left alone"
                );
            }
        }
    }
}

/// `chmod` warns that the umask kept bits the mode asked to remove only when the mode was
/// written in the option-like form, i.e. as a leading-hyphen argument before any `--`.
#[test]
fn test_umask_conflict_reported_only_for_option_like_mode() {
    // (arguments, resulting permission bits, whether the umask conflict is reported)
    let cases: &[(&[&str], u32, bool)] = &[
        (&["-w", "file"], 0o466, true),
        // A `--` after the mode does not retroactively make it an ordinary operand.
        (&["-w", "--", "file"], 0o466, true),
        (&["file", "-w"], 0o466, true),
        (&["-w", "-w", "--", "file"], 0o466, true),
        (&["--", "-w", "file"], 0o466, false),
        (&["--", "-rw", "file"], 0o022, false),
        // What matters is whether the argument itself began with a hyphen, not whether
        // the mode contains an umask-relative clause: these two modes do the same thing,
        // and only the one that looks like an option is reported.
        (&["u+x,-w", "file"], 0o566, false),
        (&["-w,u+x", "file"], 0o566, true),
        (&["--", "-w,u+x", "file"], 0o566, false),
    ];

    for (args, expected_mode, reported) in cases {
        let scene = TestScenario::new(util_name!());
        let at = &scene.fixtures;
        // 0o666 is required: on 0o644 the umask has nothing left to keep, so the
        // conflict never arises and every one of these cases would pass vacuously.
        make_file(&at.plus_as_string("file"), 0o666);

        let result = scene.ucmd().umask(0o022).args(args).run();
        let context = format!("chmod {}", args.join(" "));

        assert_eq!(
            at.metadata("file").permissions().mode() & 0o7777,
            *expected_mode,
            "{context}: wrong resulting permissions"
        );
        if *reported {
            result.code_is(1);
            assert!(
                result.stderr_str().contains("new permissions are"),
                "{context}: expected the umask conflict to be reported, got {:?}",
                result.stderr_str()
            );
        } else {
            result.success().no_stderr();
        }
    }
}

#[test]
fn test_chmod_dangling_symlink_recursive_combos() {
    // gvnix: only the in-scope row; GNU's `chmod` has no `-H`/`-L` (its `long_options`,
    // `src/chmod.c:100-111`), so those rows are dropped. The `-R` row is the reference's
    // own answer (measured: `cargo xtask gnu-run chmod -- -R u+x symlink`).
    let at_tmp = TestScenario::new(util_name!());
    let at = &at_tmp.fixtures;

    let dangling_target = "nonexistent_file";
    let symlink = "symlink";

    at.symlink_file(dangling_target, symlink);

    at_tmp
        .ucmd()
        .args(&["-R"])
        .arg("u+x")
        .umask(0o022)
        .arg(symlink)
        .fails()
        .stderr_is("chmod: cannot operate on dangling symlink 'symlink'\n");
    assert_eq!(
        at.symlink_metadata(symlink).permissions().mode(),
        get_expected_symlink_permissions(),
        "Expected symlink permissions: {:o}, but got: {:o}",
        get_expected_symlink_permissions(),
        at.symlink_metadata(symlink).permissions().mode()
    );
}

fn get_expected_symlink_permissions() -> u32 {
    0o120_777
}

#[test]
fn test_chmod_traverse_symlink_combo() {
    // gvnix: only the `-R` row (no `-H`/`-L`/`-P` in GNU's `chmod`): a link inside the
    // tree is not followed, so its target keeps its mode.
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    let expected_target_perms = 0o100_664;
    let expected_symlink_perms = get_expected_symlink_permissions();

    let directory = "dir";
    let target = "file";
    let symlink = "symlink";

    at.mkdir(directory);
    at.touch(target);
    at.symlink_file(target, &format!("{directory}/{symlink}"));

    set_permissions(at.plus(target), Permissions::from_mode(0o664)).unwrap();

    let mut ucmd = scene.ucmd();
    ucmd.args(&["-R"])
        .arg("u+x")
        .umask(0o022)
        .arg(directory)
        .succeeds()
        .no_stderr();

    let actual_target = at.metadata(target).permissions().mode();
    assert_eq!(
        actual_target, expected_target_perms,
        "expected target perms = {expected_target_perms:o}, got = {actual_target:o}"
    );

    let actual_symlink = at
        .symlink_metadata(&format!("{directory}/{symlink}"))
        .permissions()
        .mode();
    assert_eq!(
        actual_symlink, expected_symlink_perms,
        "expected symlink perms = {expected_symlink_perms:o}, got = {actual_symlink:o}"
    );
}

#[test]
fn test_chmod_recursive_symlink_to_directory_command_line() {
    // Test behavior when the symlink itself is a command-line argument.
    // gvnix: only the `-R` row, which is GNU's default: an operand named on the command
    // line is followed (`FTS_COMFOLLOW`, `chmod.c:571-573`), so the target's file is
    // changed and the tree under the link's name is walked.
    let (at, mut ucmd) = at_and_ucmd!();

    let target_dir = "target_dir";
    let symlink_to_dir = "link_dir";
    let file_in_target = "file_in_target";

    at.mkdir(target_dir);
    at.touch(format!("{target_dir}/{file_in_target}"));
    at.symlink_dir(target_dir, symlink_to_dir);

    set_permissions(
        at.plus(format!("{target_dir}/{file_in_target}")),
        Permissions::from_mode(0o644),
    )
    .unwrap();

    ucmd.args(&["-R"])
        .arg("go-rwx")
        .arg(symlink_to_dir)
        .succeeds()
        .no_stderr();

    let actual_file_perms = at
        .metadata(&format!("{target_dir}/{file_in_target}"))
        .permissions()
        .mode();
    assert_eq!(
        actual_file_perms, 0o100_600,
        "expected file perms when following symlinks = 600, got = {actual_file_perms:o}"
    );
}

#[test]
fn test_chmod_recursive_symlink_during_traversal() {
    // Test behavior when symlinks are encountered during directory traversal.
    // gvnix: only the `-R` row (GNU has no `-H`/`-L`/`-P`): a link met inside the tree
    // is not followed, so the file in its target keeps its mode.
    let (at, mut ucmd) = at_and_ucmd!();

    let directory = "dir";
    let target_dir = "target_dir";
    let symlink_to_dir = "link_dir";
    let file_in_target = "file_in_target";

    at.mkdir(directory);
    at.mkdir(target_dir);
    at.touch(format!("{target_dir}/{file_in_target}"));
    at.symlink_dir(target_dir, &format!("{directory}/{symlink_to_dir}"));

    set_permissions(
        at.plus(format!("{target_dir}/{file_in_target}")),
        Permissions::from_mode(0o644),
    )
    .unwrap();

    ucmd.args(&["-R"])
        .arg("go-rwx")
        .arg(directory)
        .succeeds()
        .no_stderr();

    let actual_file_perms = at
        .metadata(&format!("{target_dir}/{file_in_target}"))
        .permissions()
        .mode();
    assert_eq!(
        actual_file_perms, 0o100_644,
        "expected file perms when not following symlinks = 644, got = {actual_file_perms:o}"
    );
}

#[test]
fn test_chmod_non_utf8_paths() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    // Create a file with non-UTF-8 name
    // Using bytes that form an invalid UTF-8 sequence
    let non_utf8_bytes = b"test_\xFF\xFE.txt";
    let non_utf8_name = OsStr::from_bytes(non_utf8_bytes);

    // Create the file using OpenOptions with the non-UTF-8 name
    OpenOptions::new()
        .mode(0o644)
        .create(true)
        .write(true)
        .truncate(true)
        .open(at.plus(non_utf8_name))
        .unwrap();

    // Verify initial permissions
    let initial_perms = metadata(at.plus(non_utf8_name))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(initial_perms & 0o777, 0o644);

    // Test chmod with the non-UTF-8 filename
    scene
        .ucmd()
        .arg("755")
        .arg(non_utf8_name)
        .succeeds()
        .no_stderr();

    // Verify permissions were changed
    let new_perms = metadata(at.plus(non_utf8_name))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(new_perms & 0o777, 0o755);

    // Test with multiple non-UTF-8 files
    let non_utf8_bytes2 = b"file_\xC0\x80.dat";
    let non_utf8_name2 = OsStr::from_bytes(non_utf8_bytes2);

    OpenOptions::new()
        .mode(0o666)
        .create(true)
        .write(true)
        .truncate(true)
        .open(at.plus(non_utf8_name2))
        .unwrap();

    // Change permissions on both files at once
    scene
        .ucmd()
        .arg("644")
        .arg(non_utf8_name)
        .arg(non_utf8_name2)
        .succeeds()
        .no_stderr();

    // Verify both files have the new permissions
    assert_eq!(
        metadata(at.plus(non_utf8_name))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o644
    );
    assert_eq!(
        metadata(at.plus(non_utf8_name2))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o644
    );
}

#[test]
fn test_chmod_operator_only_still_calls_syscall() {
    use gvnix_test::nix::unistd::geteuid;

    // An operator with no permission letters ('+', '-', '=') leaves the mode
    // bits unchanged, yet chmod must still issue the chmod(2) call so that a
    // lack of permission is reported instead of silently succeeding. As a
    // non-root user, '/' (owned by root) is a file we cannot chmod.
    if geteuid().is_root() {
        return;
    }
    if metadata("/").map_or(0, |m| m.uid()) != 0 {
        return; // '/' is not root-owned in this environment
    }

    for op in ["+", "-", "="] {
        new_ucmd!()
            .arg(op)
            .arg("/")
            .fails()
            .code_is(1)
            .stderr_contains("changing permissions of '/'");
    }
}
