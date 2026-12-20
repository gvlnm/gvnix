// upstream: tests/by-util/test_sync.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2). Every test of that file appears
//! here under its upstream name, except the ones listed under "Excluded upstream tests" in
//! UPSTREAM.md with the reason.
//!
//! The ports are verbatim except for the imports (`uutests` → `gvnix_test`), the scratch
//! directories (`tempfile::tempdir` → a directory of our own under `std::env::temp_dir()`,
//! `tempfile` is not a dependency here; the directory is removed at the end), the `chmod`
//! helper (`ts.ccmd("chmod")` → `std::fs::set_permissions`, the same bits) and the places
//! where upstream's expectation is not the pinned GNU's. Each such place is marked
//! `// gvnix:` with the measured reference behaviour (`cargo xtask gnu-run sync -- …`), and
//! the list is in UPSTREAM.md.
//!
//! Run with `cargo xtask uutils-tests sync` (it sets `GVNIX_TEST_BIN` to a binary that
//! links every applet in the tree, which is what `TestScenario` runs as `sync`).

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed on GNU GPL-3.0-or-later.

#![allow(clippy::cast_sign_loss, clippy::cast_possible_truncation)]

use gvnix_test::new_ucmd;
#[allow(unused_imports)]
use gvnix_test::util::TestScenario;
#[allow(unused_imports)]
use gvnix_test::util_name;

/// A full sync(2) or a syncfs(2) of the test's filesystem waits for every dirty page there:
/// on a CI machine writing gigabytes to the same disk that took more than the harness's
/// default 30 s (claude/next 944790774, 3028c2ae; 2026-12-06). These tests check that it
/// succeeds, not how fast; the bound only stops a hang.
const FLUSH: std::time::Duration = std::time::Duration::from_secs(300);

/// A scratch directory of our own, named with the process id and the test's name —
/// another test process must not delete this tree while we are using it. `tempfile` is
/// not a dependency of an applet (card §11), so this is the `tempdir()` stand-in; the
/// caller removes it with `TempDir::remove` (or on drop).
struct TempDir(std::path::PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let d =
            std::env::temp_dir().join(format!("gvnix-sync-uutils-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("scratch dir");
        Self(d)
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }

    fn remove(self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn test_invalid_arg() {
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}

#[test]
fn test_sync_default() {
    new_ucmd!().timeout(FLUSH).succeeds();
}

#[test]
fn test_sync_incorrect_arg() {
    new_ucmd!().arg("--foo").fails();
}

#[test]
fn test_sync_fs() {
    // gvnix: `tempfile::tempdir()` → `TempDir` above; `fs::canonicalize` is unnecessary
    // on the platforms the tests run on (the scratch is a real directory), so the path
    // is passed as made.
    let tmp = TempDir::new("fs");
    new_ucmd!()
        .timeout(FLUSH)
        .arg("--file-system")
        .arg(tmp.path())
        .succeeds();
    tmp.remove();
}

#[test]
fn test_sync_fs_without_files_falls_back_to_full_sync() {
    new_ucmd!().timeout(FLUSH).arg("--file-system").succeeds();
}

#[test]
fn test_sync_data() {
    // Todo add a second arg
    let tmp = TempDir::new("data");
    new_ucmd!().arg("--data").arg(tmp.path()).succeeds();
    tmp.remove();
}

#[test]
fn test_sync_no_existing_files() {
    new_ucmd!()
        .arg("--data")
        .arg("do-no-exist")
        .fails()
        .stderr_contains("error opening");
}

#[test]
fn test_sync_data_but_not_file() {
    new_ucmd!()
        .arg("--data")
        .fails()
        .stderr_contains("sync: --data needs at least one argument");
}

#[cfg(any(target_os = "linux", target_os = "android"))]
#[test]
fn test_sync_no_permission_dir() {
    // gvnix: `ts.ccmd("chmod").arg("0").arg(dir)` → `std::fs::set_permissions` with the
    // same bits (a `chmod` link is not needed for a fixture); the expectations are
    // upstream's and match the pinned GNU (measured, pitfall 6: the read-only open's
    // error is the one reported when the write-only retry fails too).
    use std::os::unix::fs::PermissionsExt;
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    let dir = "foo";
    at.mkdir_all(dir);

    std::fs::set_permissions(at.plus(dir), std::fs::Permissions::from_mode(0o000))
        .expect("chmod 000 dir");
    let result = scene.ucmd().arg("--data").arg(dir).fails();
    result.stderr_contains("sync: error opening 'foo': Permission denied");
    let result = scene.ucmd().arg(dir).fails();
    result.stderr_contains("sync: error opening 'foo': Permission denied");
    // put the mode back so the fixture tree can be cleaned up
    std::fs::set_permissions(at.plus(dir), std::fs::Permissions::from_mode(0o755)).ok();
}

#[cfg(not(windows))]
#[test]
fn test_sync_no_permission_file() {
    // gvnix: `ts.ccmd("chmod")` → `std::fs::set_permissions`. The file is write-only
    // (0200): the read-only open is refused (EACCES), the write-only retry succeeds and
    // the flush goes through (pitfall 6) — `succeeds` is upstream's and matches GNU.
    use std::os::unix::fs::PermissionsExt;
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    let f = "file";
    at.touch(f);

    std::fs::set_permissions(at.plus(f), std::fs::Permissions::from_mode(0o200))
        .expect("chmod 0200 file");
    scene.ucmd().arg(f).succeeds();
    std::fs::set_permissions(at.plus(f), std::fs::Permissions::from_mode(0o644)).ok();
}

#[cfg(any(target_os = "linux", target_os = "android"))]
#[test]
fn test_sync_data_nonblock_flag_reset() {
    // Test that O_NONBLOCK flag is properly reset when syncing files
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    let test_file = "test_file.txt";

    // Create a test file
    at.write(test_file, "test content");

    // Run sync --data with the file - should succeed
    scene.ucmd().arg("--data").arg(test_file).succeeds();
}

#[cfg(any(target_os = "linux", target_os = "android"))]
#[test]
fn test_sync_fs_nonblock_flag_reset() {
    // Test that O_NONBLOCK flag is properly reset when syncing filesystems
    let tmp = TempDir::new("fs-nonblock");
    new_ucmd!()
        .timeout(FLUSH)
        .arg("--file-system")
        .arg(tmp.path())
        .succeeds();
    tmp.remove();
}

#[cfg(any(target_os = "linux", target_os = "android"))]
#[test]
fn test_sync_fdatasync_error_handling() {
    // Test that fdatasync properly handles file opening errors
    new_ucmd!()
        .arg("--data")
        .arg("/nonexistent/path/to/file")
        .fails()
        .stderr_contains("error opening");
}

#[cfg(target_vendor = "apple")]
#[test]
fn test_sync_syncfs_error_handling_macos() {
    // Test that syncfs properly handles invalid paths on macOS
    new_ucmd!()
        .arg("--file-system")
        .arg("/nonexistent/path/to/file")
        .fails()
        .stderr_contains("error opening");
}

#[test]
fn test_sync_multiple_files() {
    // Test syncing multiple files at once
    let tmp = TempDir::new("multiple");
    let file1 = tmp.path().join("file1.txt");
    let file2 = tmp.path().join("file2.txt");

    std::fs::write(&file1, "content1").unwrap();
    std::fs::write(&file2, "content2").unwrap();

    // Sync both files
    new_ucmd!().arg("--data").arg(&file1).arg(&file2).succeeds();
    tmp.remove();
}

#[test]
fn test_sync_multiple_nonexistent_files() {
    let result = new_ucmd!().arg("--data").arg("bad1").arg("bad2").fails();

    result.stderr_is(
        "sync: error opening 'bad1': No such file or directory\n\
         sync: error opening 'bad2': No such file or directory\n",
    );
}

#[cfg(not(windows))]
#[test]
fn test_sync_data_fifo_fails_immediately() {
    // gvnix: upstream asserts `stderr_contains("Invalid input")` — Rust's `io::Error`
    // wording for EINVAL. The pinned GNU prints `Invalid argument` (measured: the
    // reference's `sync` on a FIFO prints `sync: error syncing '<fifo>': Invalid
    // argument`), and GNU's output wins (card §7 pitfall 5).
    use gvnix_test::util::TestScenario;
    use std::time::Duration;
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    at.mkfifo("test-fifo");

    ts.ucmd()
        .arg("--data")
        .arg(at.plus_as_string("test-fifo"))
        .timeout(Duration::from_secs(2))
        .fails()
        .stderr_contains("error syncing")
        .stderr_contains("test-fifo")
        .stderr_contains("Invalid argument");
}
