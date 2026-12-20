// upstream: tests/by-util/test_shred.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2), same names. Run with
//! `cargo xtask uutils-tests shred`.
//!
// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

// spell-checker:ignore wipesync unlin wipesyn

//! gvnix: `shred` follows GNU 9.4, not uutils, so a few upstream tests are **not** ported
//! and are listed under "Excluded upstream tests" in UPSTREAM.md: the two pass-sequence
//! tests (`test_shred_twenty_passes_with_known_random_source`,
//! `test_shred_nineteen_passes_first_and_last_are_random`) and
//! `test_random_source_regular_file` assert on uutils' `Isaac`-derived pass order and file
//! bytes, which differ from GNU's `randint`/ISAAC schedule gvnix reproduces; the
//! `diagnostics` module asserts on uutils' terminal-snippet renderer, which gvnix does not
//! have. Everything else is ported with its upstream name.

use gvnix_test::util::TestScenario;
use gvnix_test::{at_and_ucmd, new_ucmd, util_name};

const PATTERNS: [&str; 22] = [
    "000000", "ffffff", "555555", "aaaaaa", "249249", "492492", "6db6db", "924924", "b6db6d",
    "db6db6", "111111", "222222", "333333", "444444", "666666", "777777", "888888", "999999",
    "bbbbbb", "cccccc", "dddddd", "eeeeee",
];

#[test]
fn test_invalid_arg() {
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}

#[test]
fn test_invalid_remove_arg() {
    new_ucmd!().arg("--remove=unknown").fails_with_code(1);
}

#[test]
fn test_ambiguous_remove_arg() {
    new_ucmd!().arg("--remove=wip").fails_with_code(1);
}

#[test]
fn test_shred() {
    let (at, mut ucmd) = at_and_ucmd!();

    let file = "test_shred";
    let file_original_content = "test_shred file content";

    at.write(file, file_original_content);

    ucmd.arg(file).succeeds();

    // File exists
    assert!(at.file_exists(file));
    // File is obfuscated
    assert_ne!(at.read_bytes(file), file_original_content.as_bytes());
}

#[test]
fn test_shred_remove() {
    let (at, mut ucmd) = at_and_ucmd!();

    let file = "test_shred_remove";
    at.touch(file);

    ucmd.arg("--remove").arg(file).succeeds();

    // File was deleted
    assert!(!at.file_exists(file));
}

#[test]
fn test_shred_remove_unlink() {
    // spell-checker:disable-next-line
    for argument in ["--remove=unlink", "--remove=unlin", "--remove=u"] {
        let (at, mut ucmd) = at_and_ucmd!();
        let file = "test_shred_remove_unlink";
        at.touch(file);
        ucmd.arg(argument).arg(file).succeeds();
        // File was deleted
        assert!(!at.file_exists(file));
    }
}

#[test]
fn test_shred_remove_unlink_relative_path() {
    let (at, mut ucmd) = at_and_ucmd!();

    at.mkdir_all("dir1/dir2");
    at.write("dir1/dir2/file1", "test data");

    ucmd.arg("--remove=unlink")
        .arg("dir1/dir2/file1")
        .succeeds();

    assert!(!at.file_exists("dir1/dir2/file1"));
}

#[test]
fn test_shred_remove_wipe() {
    let (at, mut ucmd) = at_and_ucmd!();

    let file = "test_shred_remove_wipe";
    at.touch(file);

    ucmd.arg("--remove=wipe").arg(file).succeeds();

    // File was deleted
    assert!(!at.file_exists(file));
}

#[test]
fn test_shred_remove_wipesync() {
    // spell-checker:disable-next-line
    for argument in ["--remove=wipesync", "--remove=wipesyn", "--remove=wipes"] {
        let (at, mut ucmd) = at_and_ucmd!();
        let file = "test_shred_remove_wipesync";
        at.touch(file);
        ucmd.arg(argument).arg(file).succeeds();
        // File was deleted
        assert!(!at.file_exists(file));
    }
}

#[test]
fn test_shred_u() {
    let (at, mut ucmd) = at_and_ucmd!();

    let file_a = "test_shred_remove_a";
    let file_b = "test_shred_remove_b";

    // Create file_a and file_b.
    at.touch(file_a);
    at.touch(file_b);

    // Shred file_a.
    ucmd.arg("-u").arg(file_a).succeeds();

    // file_a was deleted, file_b exists.
    assert!(!at.file_exists(file_a));
    assert!(at.file_exists(file_b));
}

#[test]
fn test_shred_force() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    let file = "test_shred_force";

    // Create the file.
    at.touch(file);
    assert!(at.file_exists(file));

    // Make it readonly.
    at.set_readonly(file);

    // Try shred -u: it cannot open a readonly file for writing.
    scene.ucmd().arg("-u").arg(file).fails();

    // file was not deleted because it is readonly.
    assert!(at.file_exists(file));

    // Try shred -u -f: -f adds owner-write, then it succeeds.
    scene.ucmd().arg("-u").arg("-f").arg(file).succeeds();

    // file was deleted.
    assert!(!at.file_exists(file));
}

#[test]
fn test_hex() {
    let (at, mut ucmd) = at_and_ucmd!();

    let file = "test_hex";

    at.touch(file);

    ucmd.arg("--size=0x10").arg(file).succeeds();
}

#[test]
fn test_shred_empty() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    let file_a = "test_shred_remove_a";

    at.touch(file_a);

    // Shred file_a and verify that, as it is empty, it doesn't have "pass 1/3 (random)"
    scene
        .ucmd()
        .arg("-uv")
        .arg(file_a)
        .succeeds()
        .stderr_does_not_contain("1/3 (random)");

    assert!(!at.file_exists(file_a));

    // if the file isn't empty, we should have random
    at.touch(file_a);
    at.write(file_a, "1");
    scene
        .ucmd()
        .arg("-uv")
        .arg(file_a)
        .succeeds()
        .stderr_contains("1/3 (random)");

    assert!(!at.file_exists(file_a));
}

#[test]
#[cfg(unix)]
fn test_shred_fail_no_perm() {
    use std::fs::{Permissions, set_permissions};
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    let dir = "dir";

    let file = "test_shred_remove_a";

    let binding = Path::new("dir").join(file);
    let path = binding.to_str().unwrap();
    at.mkdir(dir);
    at.touch(path);
    // gvnix: upstream uses `ccmd("chmod").arg("a-w")`; the port sets the mode directly so
    // the test needs no external command (UPSTREAM.md "Excluded" note on `ccmd`).
    set_permissions(at.plus_as_string(dir), Permissions::from_mode(0o555)).unwrap();

    let result = scene.ucmd().arg("-uv").arg(path).fails();
    let err = result.stderr_str().to_string();
    assert!(
        err.contains("renam") || err.contains("Permission denied") || err.contains("failed"),
        "expected a rename/permission failure, got: {err}"
    );

    // Restore so the fixture directory can be cleaned up.
    set_permissions(at.plus_as_string(dir), Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn test_shred_verbose_no_padding_1() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "foo";
    at.write(file, "non-empty");
    ucmd.arg("-vn1")
        .arg(file)
        .succeeds()
        .stderr_only("shred: foo: pass 1/1 (random)...\n");
}

#[test]
fn test_shred_verbose_no_padding_10() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "foo";
    at.write(file, "non-empty");
    ucmd.arg("-vn10")
        .arg(file)
        .succeeds()
        .stderr_contains("shred: foo: pass 1/10 (random)...\n");
}

#[test]
fn test_all_patterns_present() {
    let (at, mut ucmd) = at_and_ucmd!();

    let file = "foo.txt";
    at.write(file, "bar");

    let result = ucmd.arg("-vn25").arg(file).succeeds();

    for pat in PATTERNS {
        result.stderr_contains(pat);
    }
}

#[test]
fn test_random_source_open_error_includes_cause() {
    let (at, mut ucmd) = at_and_ucmd!();

    at.touch("target");

    ucmd.arg("--random-source=missing")
        .arg("target")
        .fails()
        .stderr_only("shred: missing: No such file or directory\n");
}

#[test]
fn test_random_source_dir() {
    let (at, mut ucmd) = at_and_ucmd!();

    at.mkdir("source");
    let file = "foo.txt";
    at.write(file, "a");

    // The test verifies that shred stops immediately on error instead of continuing.
    // gvnix: opening a directory for reading fails, so the random-source read errors out
    // before any pass runs (GNU: `shred: 'source': read error: Is a directory`).
    ucmd.arg("-v")
        .arg("--random-source=source")
        .arg(file)
        .fails()
        .stderr_does_not_contain("pass 2/3")
        .stderr_does_not_contain("pass 3/3");
}

#[test]
fn test_shred_rename_exhaustion() {
    // GNU: tests/shred/shred-remove.sh
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    at.touch("test");
    at.touch("000");

    scene
        .ucmd()
        .arg("-vu")
        .arg("test")
        .succeeds()
        .stderr_contains("renamed to 0000")
        .stderr_contains("renamed to 001")
        .stderr_contains("renamed to 00")
        .stderr_contains("removed");

    assert!(!at.file_exists("test"));
}

#[test]
#[cfg(unix)]
fn test_shred_non_utf8_paths() {
    use std::os::unix::ffi::OsStrExt;
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    let file_name = std::ffi::OsStr::from_bytes(b"test_\xFF\xFE.txt");
    std::fs::write(at.plus(file_name), "test content").unwrap();

    // Test that shred can handle non-UTF-8 filenames
    ts.ucmd().arg(file_name).succeeds();
}

#[test]
fn test_shred_trailing_slash_on_file() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    at.touch("a");
    scene
        .ucmd()
        .arg("a/")
        .fails()
        .stderr_contains("Not a directory");
}

#[test]
fn test_shred_trailing_slash_on_dir() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    at.mkdir("d");
    scene
        .ucmd()
        .arg("d/")
        .fails()
        .stderr_contains("Is a directory");
}

#[test]
#[cfg(unix)]
fn test_shred_inaccessible_file_reports_real_error() {
    // A file whose parent directory lacks search permission must not be
    // misreported as "No such file or directory".
    use std::fs::{Permissions, set_permissions};
    use std::os::unix::fs::PermissionsExt;

    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    at.mkdir("locked");
    at.touch("locked/file");
    set_permissions(at.plus_as_string("locked"), Permissions::from_mode(0o000)).unwrap();

    let result = scene.ucmd().arg("locked/file").fails();
    result.stderr_contains("Permission denied");
    assert!(
        !result.stderr_str().contains("No such file"),
        "shred misreported an inaccessible file as missing: {}",
        result.stderr_str()
    );

    // Restore search permission so the fixture directory can be cleaned up.
    set_permissions(at.plus_as_string("locked"), Permissions::from_mode(0o755)).unwrap();
}
#[test]
fn test_plain_message_when_stderr_is_a_pipe() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.touch("wipe_me");

    // gvnix: upstream spells the value with ASCII `'…'`; the reference's `quote()` uses
    // U+2018/U+2019 in a UTF-8 locale, so this asserts the reference's quotes. See
    // UPSTREAM.md "Upstream bugs found". gvnix has no terminal-snippet renderer, so the
    // plain message is what a pipe (and gvnix, always) receives.
    ucmd.args(&["-s", "4vv", "wipe_me"])
        .fails_with_code(1)
        .stderr_is("shred: invalid file size: ‘4vv’\n");

    // The file must be left alone when the size does not parse.
    assert!(at.file_exists("wipe_me"));
}
