// upstream: tests/by-util/test_mv.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2). Every test of that file appears
//! here under its upstream name, except the ones listed under "Excluded upstream tests"
//! in UPSTREAM.md with the reason.
//!
//! The ports are verbatim except for the imports (`uutests` → `gvnix_test`, `tempfile` →
//! the `other_fs` helper below), and the places where upstream's expectation is not the
//! pinned GNU's or a flag the card puts out of scope is involved. Each such place is
//! marked `// gvnix:` with the measured reference behaviour (`cargo xtask gnu-run mv -- …`),
//! and the list is in UPSTREAM.md.
//!
//! Run with `cargo xtask uutils-tests mv` (it sets `GVNIX_TEST_BIN` to a binary that links
//! every applet in the tree, which is what `TestScenario` runs as `mv`).

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

#![allow(
    clippy::cast_sign_loss,
    clippy::cast_possible_truncation,
    clippy::too_many_lines
)]

#[allow(unused_imports)]
use std::io::Write;
// gvnix: upstream imports these from `std::path` and the `time` crate directly; here the
// same names come from the API's re-exports (04 §1: use those, so versions stay unified).
#[allow(unused_imports)]
use gvnix_applet_api::prelude::time;
#[allow(unused_imports)]
use gvnix_test::util::TerminalSimulation;
#[allow(unused_imports)]
use std::path::Path;
/// gvnix: upstream asks `tempfile` for a directory on a **second file system**
/// (`TempDir::new_in("/dev/shm/")`); `tempfile` is not one of the crates an applet may
/// depend on (04 §1), so this is the same thing with `std::fs`: a private directory under
/// `/dev/shm`, removed on drop. It answers `None` when `/dev/shm` is not a separate
/// device — the assumption every one of these tests makes — and the test then stops
/// without asserting anything, as upstream's `#[cfg(target_os = "linux")]` guards stop
/// them elsewhere.
fn other_fs() -> Option<OtherFs> {
    use std::os::unix::fs::MetadataExt;
    use std::sync::atomic::{AtomicUsize, Ordering};
    static N: AtomicUsize = AtomicUsize::new(0);
    let base = std::path::Path::new("/dev/shm");
    if !base.is_dir() {
        eprintln!("skip: /dev/shm is not a directory here");
        return None;
    }
    let path = base.join(format!(
        "gvnix-mv-test-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("create a directory in /dev/shm");
    let here = std::env::current_dir().expect("current directory");
    let dev = |p: &std::path::Path| std::fs::metadata(p).ok().map(|m| m.dev());
    if dev(&path) == dev(&here) {
        eprintln!("skip: /dev/shm is the same device as {here:?}");
        let _ = std::fs::remove_dir_all(&path);
        return None;
    }
    Some(OtherFs(path))
}

struct OtherFs(std::path::PathBuf);

impl OtherFs {
    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for OtherFs {
    // gvnix: a guard, and its removal may not be ignored silently. Review round 1
    // (FINDING 2) counted 95 `/dev/shm/gvnix-mv-test-<pid>-<n>` directories here,
    // 21 of them holding a mode-555 directory: `remove_dir_all` cannot walk one,
    // and the old `let _ =` dropped that error. `chmod -R u+rwx` runs first, so
    // the tree is walkable when the test is done with it, and a failed removal is
    // printed: a leftover has to show up in the test log, not in `/dev/shm`.
    fn drop(&mut self) {
        chmod_rwx(&self.0);
        if let Err(e) = std::fs::remove_dir_all(&self.0) {
            eprintln!("mv test: left {} behind: {e}", self.0.display());
        }
    }
}

/// `chmod -R u+rwx`, parent first, so an unreadable directory is opened up before
/// anything below it is visited (the shape `applets/rm/src/run.rs:1148-1166` uses).
/// Only **directories** are changed: `set_permissions` follows a symbolic link, so
/// chmodding one would change the mode of a file outside the fixture, and a plain
/// file's mode never stops `remove_dir_all` (review round 2, not-blocking item).
fn chmod_rwx(d: &std::path::Path) {
    let mut stack = vec![d.to_path_buf()];
    while let Some(p) = stack.pop() {
        let _ = std::fs::set_permissions(&p, std::os::unix::fs::PermissionsExt::from_mode(0o700));
        if let Ok(rd) = std::fs::read_dir(p) {
            for e in rd.flatten() {
                let q = e.path();
                if e.file_type().is_ok_and(|t| t.is_dir()) {
                    stack.push(q);
                }
            }
        }
    }
}

#[allow(unused_imports)]
use gvnix_test::at_and_ucmd;
use gvnix_test::new_ucmd;
#[allow(unused_imports)]
use gvnix_test::util::TestScenario;
#[allow(unused_imports)]
use gvnix_test::util_name;

// upstream: tests/by-util/test_mv.rs:23
#[test]
fn test_mv_invalid_arg() {
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}
// upstream: tests/by-util/test_mv.rs:28
#[test]
fn test_mv_missing_dest() {
    let (at, mut ucmd) = at_and_ucmd!();
    let dir = "dir";

    at.mkdir(dir);

    ucmd.arg(dir).fails();
}
// upstream: tests/by-util/test_mv.rs:38
#[test]
fn test_mv_rename_dir() {
    let (at, mut ucmd) = at_and_ucmd!();
    let dir1 = "test_mv_rename_dir";
    let dir2 = "test_mv_rename_dir2";

    at.mkdir(dir1);

    ucmd.arg(dir1).arg(dir2).succeeds().no_stderr();

    assert!(at.dir_exists(dir2));
}
// upstream: tests/by-util/test_mv.rs:51
#[test]
fn test_mv_rename_file() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file1 = "test_mv_rename_file";
    let file2 = "test_mv_rename_file2";

    at.touch(file1);

    ucmd.arg(file1).arg(file2).succeeds().no_stderr();
    assert!(at.file_exists(file2));
}
// upstream: tests/by-util/test_mv.rs:63
#[test]
fn test_mv_with_source_file_opened_and_target_file_exists() {
    let (at, mut ucmd) = at_and_ucmd!();

    let src = "source_file_opened";
    let dst = "target_file_exists";

    let f = at.make_file(src);

    at.touch(dst);

    ucmd.arg(src).arg(dst).succeeds().no_output();

    drop(f);
}
// upstream: tests/by-util/test_mv.rs:79
#[test]
fn test_mv_move_file_into_dir() {
    let (at, mut ucmd) = at_and_ucmd!();
    let dir = "test_mv_move_file_into_dir_dir";
    let file = "test_mv_move_file_into_dir_file";

    at.mkdir(dir);
    at.touch(file);

    ucmd.arg(file).arg(dir).succeeds().no_stderr();

    assert!(at.file_exists(format!("{dir}/{file}")));
}
// upstream: tests/by-util/test_mv.rs:93
#[test]
fn test_mv_move_file_into_dir_with_target_arg() {
    let (at, mut ucmd) = at_and_ucmd!();
    let dir = "test_mv_move_file_into_dir_with_target_arg_dir";
    let file = "test_mv_move_file_into_dir_with_target_arg_file";

    at.mkdir(dir);
    at.touch(file);

    ucmd.arg("--target")
        .arg(dir)
        .arg(file)
        .succeeds()
        .no_stderr();

    assert!(at.file_exists(format!("{dir}/{file}")));
}
// upstream: tests/by-util/test_mv.rs:111
#[test]
fn test_mv_move_file_into_file_with_target_arg() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file1 = "test_mv_move_file_into_file_with_target_arg_file1";
    let file2 = "test_mv_move_file_into_file_with_target_arg_file2";

    at.touch(file1);
    at.touch(file2);

    ucmd.arg("--target")
        .arg(file1)
        .arg(file2)
        .fails()
        .stderr_only(format!("mv: target directory '{file1}': Not a directory\n"));

    assert!(at.file_exists(file1));
}
// upstream: tests/by-util/test_mv.rs:129
#[test]
fn test_mv_move_multiple_files_into_file() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file1 = "test_mv_move_multiple_files_into_file1";
    let file2 = "test_mv_move_multiple_files_into_file2";
    let file3 = "test_mv_move_multiple_files_into_file3";

    at.touch(file1);
    at.touch(file2);
    at.touch(file3);

    ucmd.arg(file1)
        .arg(file2)
        .arg(file3)
        .fails()
        .stderr_only(format!("mv: target '{file3}': Not a directory\n"));

    assert!(at.file_exists(file1));
    assert!(at.file_exists(file2));
}
// upstream: tests/by-util/test_mv.rs:150
#[test]
fn test_mv_move_file_between_dirs() {
    let (at, mut ucmd) = at_and_ucmd!();
    let dir1 = "test_mv_move_file_between_dirs_dir1";
    let dir2 = "test_mv_move_file_between_dirs_dir2";
    let file = "test_mv_move_file_between_dirs_file";

    at.mkdir(dir1);
    at.mkdir(dir2);
    at.touch(format!("{dir1}/{file}"));

    assert!(at.file_exists(format!("{dir1}/{file}")));

    ucmd.arg(format!("{dir1}/{file}"))
        .arg(dir2)
        .succeeds()
        .no_stderr();

    assert!(!at.file_exists(format!("{dir1}/{file}")));
    assert!(at.file_exists(format!("{dir2}/{file}")));
}
// upstream: tests/by-util/test_mv.rs:172
#[test]
fn test_mv_strip_slashes() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    let dir = "test_mv_strip_slashes_dir";
    let file = "test_mv_strip_slashes_file";
    let mut source = file.to_owned();
    source.push('/');

    at.mkdir(dir);
    at.touch(file);

    scene.ucmd().arg(&source).arg(dir).fails();

    assert!(!at.file_exists(format!("{dir}/{file}")));

    scene
        .ucmd()
        .arg("--strip-trailing-slashes")
        .arg(source)
        .arg(dir)
        .succeeds()
        .no_stderr();

    assert!(at.file_exists(format!("{dir}/{file}")));
}
// upstream: tests/by-util/test_mv.rs:199
#[test]
fn test_mv_multiple_files() {
    let (at, mut ucmd) = at_and_ucmd!();
    let target_dir = "test_mv_multiple_files_dir";
    let file_a = "test_mv_multiple_file_a";
    let file_b = "test_mv_multiple_file_b";

    at.mkdir(target_dir);
    at.touch(file_a);
    at.touch(file_b);

    ucmd.arg(file_a)
        .arg(file_b)
        .arg(target_dir)
        .succeeds()
        .no_stderr();

    assert!(at.file_exists(format!("{target_dir}/{file_a}")));
    assert!(at.file_exists(format!("{target_dir}/{file_b}")));
}
// upstream: tests/by-util/test_mv.rs:220
#[test]
fn test_mv_multiple_folders() {
    let (at, mut ucmd) = at_and_ucmd!();
    let target_dir = "test_mv_multiple_dirs_dir";
    let dir_a = "test_mv_multiple_dir_a";
    let dir_b = "test_mv_multiple_dir_b";

    at.mkdir(target_dir);
    at.mkdir(dir_a);
    at.mkdir(dir_b);

    ucmd.arg(dir_a)
        .arg(dir_b)
        .arg(target_dir)
        .succeeds()
        .no_stderr();

    assert!(at.dir_exists(format!("{target_dir}/{dir_a}")));
    assert!(at.dir_exists(format!("{target_dir}/{dir_b}")));
}
// upstream: tests/by-util/test_mv.rs:316
#[test]
fn test_mv_interactive_no_clobber_force_last_arg_wins() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    let file_a = "a.txt";
    let file_b = "b.txt";

    at.touch(file_a);
    at.touch(file_b);

    // gvnix: all three of upstream's cases pass `-i`, which the card puts out of scope
    // (§3), and `--debug`. The half that is in scope — of `-f` and `-n` only the final
    // one takes effect — is what is asserted here, with the reference's messages
    // (measured: `cargo xtask gnu-run mv -- a b -f -n` → `not replacing 'b.txt'`, exit 1;
    // `… a b -n -f` → the move). Pinned as `mv-last-flag-wins` and `mv-f-after-n`.
    scene
        .ucmd()
        .args(&[file_a, file_b, "-f", "-n"])
        .fails()
        .stderr_only(format!("mv: not replacing '{file_b}'\n"));

    at.write(file_a, "aa");

    scene
        .ucmd()
        .args(&[file_a, file_b, "-n", "-f"])
        .succeeds()
        .no_output();

    assert!(!at.file_exists(file_a));
    assert_eq!("aa", at.read(file_b));
}
// upstream: tests/by-util/test_mv.rs:369
#[test]
fn test_mv_no_clobber() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file_a = "test_mv_no_clobber_file_a";
    let file_b = "test_mv_no_clobber_file_b";

    at.touch(file_a);
    at.touch(file_b);

    // gvnix: upstream also passes `--debug` and expects its "skipped" line; `--debug` is
    // out of scope (card §3). The reference's answer for a plain `-n` skip is what is
    // asserted here (measured: `cargo xtask gnu-run mv -- -n a b`), and it is exit 1.
    ucmd.arg("-n")
        .arg(file_a)
        .arg(file_b)
        .fails()
        .stderr_only("mv: not replacing 'test_mv_no_clobber_file_b'\n");

    assert!(at.file_exists(file_a));
    assert!(at.file_exists(file_b));
}
// upstream: tests/by-util/test_mv.rs:389
#[test]
fn test_mv_replace_file() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file_a = "test_mv_replace_file_a";
    let file_b = "test_mv_replace_file_b";

    at.touch(file_a);
    at.touch(file_b);

    ucmd.arg(file_a).arg(file_b).succeeds().no_stderr();

    assert!(!at.file_exists(file_a));
    assert!(at.file_exists(file_b));
}
// upstream: tests/by-util/test_mv.rs:405
#[test]
#[cfg(all(unix, not(target_os = "android")))]
fn test_mv_replace_symlink_with_symlink() {
    let (at, mut ucmd) = at_and_ucmd!();

    at.mkdir("a");
    at.mkdir("b");
    at.touch("a/empty_file_a");
    at.touch("b/empty_file_b");

    at.symlink_dir("a", "symlink_a");
    at.symlink_dir("b", "symlink_b");

    assert_eq!(at.read("symlink_a/empty_file_a"), "");

    ucmd.arg("-T")
        .arg("symlink_b")
        .arg("symlink_a")
        .succeeds()
        .no_stderr();

    assert!(at.file_exists("symlink_a/empty_file_b"));
    assert!(!at.file_exists("symlink_a/empty_file_a"));
    assert!(!at.symlink_exists("symlink_b"));
}
// upstream: tests/by-util/test_mv.rs:431
#[test]
#[cfg(all(unix, not(target_os = "android")))]
fn test_mv_replace_symlink_with_directory() {
    let (at, mut ucmd) = at_and_ucmd!();

    at.touch("a");
    at.mkdir("b");
    at.touch("b/empty_file_b");

    at.symlink_file("a", "symlink");

    ucmd.arg("-T")
        .arg("b")
        .arg("symlink")
        .fails()
        .stderr_contains("cannot overwrite non-directory")
        .stderr_contains("with directory");
}
// upstream: tests/by-util/test_mv.rs:450
#[test]
#[cfg(all(unix, not(target_os = "android")))]
fn test_mv_replace_symlink_with_file() {
    let (at, mut ucmd) = at_and_ucmd!();

    at.touch("a");
    at.touch("b");

    at.symlink_file("a", "symlink");

    ucmd.arg("-T")
        .arg("b")
        .arg("symlink")
        .succeeds()
        .no_stderr();

    assert!(at.file_exists("symlink"));
    assert!(!at.is_symlink("symlink"));
    assert!(!at.file_exists("b"));
    assert!(at.file_exists("a"));
}
// upstream: tests/by-util/test_mv.rs:472
#[test]
#[cfg(all(unix, not(target_os = "android")))]
fn test_mv_file_to_broken_symlink_file() {
    let (at, mut ucmd) = at_and_ucmd!();

    at.touch("file");
    at.symlink_file("missing-target", "broken");

    ucmd.arg("file").arg("broken").succeeds().no_stderr();

    assert!(at.file_exists("broken"));
    assert!(!at.is_symlink("broken"));
    assert!(!at.file_exists("file"));
}
// upstream: tests/by-util/test_mv.rs:487
#[test]
#[cfg(all(unix, not(target_os = "android")))]
fn test_mv_file_to_broken_symlink_directory() {
    let (at, mut ucmd) = at_and_ucmd!();

    at.touch("file");
    at.symlink_dir("missing-target", "broken");

    ucmd.arg("file").arg("broken").succeeds().no_stderr();

    assert!(at.file_exists("broken"));
    assert!(!at.is_symlink("broken"));
    assert!(!at.file_exists("file"));
}
// upstream: tests/by-util/test_mv.rs:502
#[test]
#[cfg(all(unix, not(target_os = "android")))]
fn test_mv_file_to_symlink_directory() {
    let (at, mut ucmd) = at_and_ucmd!();

    at.mkdir("a");
    at.touch("a/empty_file_a");
    at.touch("b");

    at.symlink_dir("a", "symlink");

    assert!(at.file_exists("symlink/empty_file_a"));

    ucmd.arg("b").arg("symlink").succeeds().no_stderr();

    assert!(at.dir_exists("symlink"));
    assert!(at.is_symlink("symlink"));
    assert!(at.file_exists("symlink/b"));
    assert!(!at.file_exists("b"));
    assert!(at.dir_exists("a"));
    assert!(at.file_exists("a/b"));
}
// upstream: tests/by-util/test_mv.rs:524
#[test]
fn test_mv_force_replace_file() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file_a = "test_mv_force_replace_file_a";
    let file_b = "test_mv_force_replace_file_b";

    at.touch(file_a);
    at.touch(file_b);

    ucmd.arg("--force")
        .arg(file_a)
        .arg(file_b)
        .succeeds()
        .no_stderr();

    assert!(!at.file_exists(file_a));
    assert!(at.file_exists(file_b));
}
// upstream: tests/by-util/test_mv.rs:543
#[test]
fn test_mv_same_file() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file_a = "test_mv_same_file_a";

    at.touch(file_a);
    ucmd.arg(file_a)
        .arg(file_a)
        .fails()
        .stderr_only(format!("mv: '{file_a}' and '{file_a}' are the same file\n"));
}
// upstream: tests/by-util/test_mv.rs:556
#[test]
#[cfg(all(unix, not(target_os = "android")))]
fn test_mv_same_hardlink() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file_a = "test_mv_same_file_a";
    let file_b = "test_mv_same_file_b";
    at.touch(file_a);

    at.hard_link(file_a, file_b);

    at.touch(file_a);
    ucmd.arg(file_a)
        .arg(file_b)
        .fails()
        .stderr_only(format!("mv: '{file_a}' and '{file_b}' are the same file\n"));
}
// upstream: tests/by-util/test_mv.rs:573
#[test]
#[cfg(all(unix, not(target_os = "android")))]
fn test_mv_dangling_symlink_to_folder() {
    let (at, mut ucmd) = at_and_ucmd!();

    at.symlink_file("404", "abc");
    at.mkdir("x");

    ucmd.arg("abc").arg("x").succeeds();

    assert!(at.symlink_exists("x/abc"));
}
// upstream: tests/by-util/test_mv.rs:586
#[test]
#[cfg(all(unix, not(target_os = "android")))]
fn test_mv_same_symlink() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file_a = "test_mv_same_file_a";
    let file_b = "test_mv_same_file_b";
    let file_c = "test_mv_same_file_c";

    at.touch(file_a);

    at.symlink_file(file_a, file_b);

    ucmd.arg(file_b)
        .arg(file_a)
        .fails()
        .stderr_only(format!("mv: '{file_b}' and '{file_a}' are the same file\n"));

    let (at2, mut ucmd2) = at_and_ucmd!();
    at2.touch(file_a);

    at2.symlink_file(file_a, file_b);
    ucmd2.arg(file_a).arg(file_b).succeeds();
    assert!(at2.file_exists(file_b));
    assert!(!at2.file_exists(file_a));

    let (at3, mut ucmd3) = at_and_ucmd!();
    at3.touch(file_a);

    at3.symlink_file(file_a, file_b);
    at3.symlink_file(file_b, file_c);

    ucmd3.arg(file_c).arg(file_b).succeeds();
    assert!(!at3.symlink_exists(file_c));
    assert!(at3.symlink_exists(file_b));

    let (at4, mut ucmd4) = at_and_ucmd!();
    at4.touch(file_a);

    at4.symlink_file(file_a, file_b);
    at4.symlink_file(file_b, file_c);

    ucmd4
        .arg(file_c)
        .arg(file_a)
        .fails()
        .stderr_only(format!("mv: '{file_c}' and '{file_a}' are the same file\n"));
}
// upstream: tests/by-util/test_mv.rs:634
#[test]
#[cfg(all(unix, not(target_os = "android")))]
fn test_mv_same_broken_symlink() {
    let (at, mut ucmd) = at_and_ucmd!();

    at.symlink_file("missing-target", "broken");

    ucmd.arg("broken")
        .arg("broken")
        .fails()
        .stderr_only("mv: 'broken' and 'broken' are the same file\n");
}
// upstream: tests/by-util/test_mv.rs:647
#[test]
#[cfg(all(unix, not(target_os = "android")))]
fn test_mv_symlink_into_target() {
    let (at, mut ucmd) = at_and_ucmd!();

    at.mkdir("dir");
    at.symlink_file("dir", "dir-link");

    ucmd.arg("dir-link").arg("dir").succeeds();
}
// upstream: tests/by-util/test_mv.rs:658
#[cfg(target_os = "linux")]
#[test]
fn test_mv_broken_symlink_to_another_fs() {
    let scene = TestScenario::new(util_name!());

    scene.fixtures.mkdir("foo");
    scene.fixtures.symlink_file("missing", "foo/dangling");

    let Some(other_fs_tempdir) = other_fs() else {
        return;
    };
    let dest = other_fs_tempdir.path().join("foo");

    scene.ucmd().arg("foo").arg(dest).succeeds().no_output();
}
// upstream: tests/by-util/test_mv.rs:675
#[test]
#[cfg(all(unix, not(target_os = "android")))]
fn test_mv_hardlink_to_symlink() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "file";
    let symlink_file = "symlink";
    let hardlink_to_symlink_file = "hardlink_to_symlink";

    at.touch(file);
    at.symlink_file(file, symlink_file);
    at.hard_link(symlink_file, hardlink_to_symlink_file);

    ucmd.arg(symlink_file).arg(hardlink_to_symlink_file).fails();

    // gvnix: upstream's second half runs the same move with `--backup`, which the card
    // puts out of scope (§3); it is left out rather than half-implemented.
}
// upstream: tests/by-util/test_mv.rs:813
#[test]
fn test_mv_same_file_not_dot_dir() {
    let (at, mut ucmd) = at_and_ucmd!();
    let dir = "test_mv_errors_dir";

    at.mkdir(dir);
    ucmd.arg(dir).arg(dir).fails().stderr_only(format!(
        "mv: cannot move '{dir}' to a subdirectory of itself, '{dir}/{dir}'\n",
    ));
}
// upstream: tests/by-util/test_mv.rs:824
#[test]
fn test_mv_same_file_dot_dir() {
    let (_at, mut ucmd) = at_and_ucmd!();

    // gvnix: upstream expects `'.' and '.'`. The reference names the destination it
    // built, `./.` (measured: `cargo xtask gnu-run mv -- . .`), because `mv.c` moves
    // `.` into the target directory with `file_name_concat(".", ".")`. UPSTREAM.md,
    // "Upstream bugs found" 4.
    ucmd.arg(".")
        .arg(".")
        .fails()
        .stderr_only("mv: '.' and './.' are the same file\n");
}
// upstream: tests/by-util/test_mv.rs:1200
#[test]
fn test_mv_update_option() {
    use std::fs::{File, FileTimes};
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    let file_a = "test_mv_update_option_file_a";
    let file_b = "test_mv_update_option_file_b";

    at.touch(file_a);
    at.touch(file_b);
    let ts = time::OffsetDateTime::now_utc();
    let now = ts.into();
    let later = (ts + time::Duration::seconds(3600)).into();
    let times_now = FileTimes::new().set_accessed(now).set_modified(now);
    let times_later = FileTimes::new().set_accessed(now).set_modified(later);
    File::options()
        .write(true)
        .open(at.plus_as_string(file_a))
        .unwrap()
        .set_times(times_now)
        .unwrap();
    File::options()
        .write(true)
        .open(at.plus_as_string(file_b))
        .unwrap()
        .set_times(times_later)
        .unwrap();

    scene
        .ucmd()
        .arg("--update")
        .arg(file_a)
        .arg(file_b)
        .succeeds();

    assert!(at.file_exists(file_a));
    assert!(at.file_exists(file_b));

    scene
        .ucmd()
        .arg("--update")
        .arg(file_b)
        .arg(file_a)
        .succeeds()
        .no_stderr();

    assert!(at.file_exists(file_a));
    assert!(!at.file_exists(file_b));
}
// upstream: tests/by-util/test_mv.rs:1250
#[test]
fn test_mv_update_with_dest_ending_with_slash() {
    let (at, mut ucmd) = at_and_ucmd!();
    let source = "source";
    let dest = "destination/";

    at.mkdir("source");

    ucmd.arg("--update").arg(source).arg(dest).succeeds();

    assert!(!at.dir_exists(source));
    assert!(at.dir_exists(dest));
}
// upstream: tests/by-util/test_mv.rs:1264
#[test]
fn test_mv_arg_update_none() {
    let (at, mut ucmd) = at_and_ucmd!();

    let file1 = "test_mv_arg_update_none_file1";
    let file2 = "test_mv_arg_update_none_file2";
    let file1_content = "file1 content\n";
    let file2_content = "file2 content\n";

    at.write(file1, file1_content);
    at.write(file2, file2_content);

    ucmd.arg(file1)
        .arg(file2)
        .arg("--update=none")
        .succeeds()
        .no_output();

    assert_eq!(at.read(file2), file2_content);
}
// upstream: tests/by-util/test_mv.rs:1285
#[test]
fn test_mv_arg_update_all() {
    let (at, mut ucmd) = at_and_ucmd!();

    let file1 = "test_mv_arg_update_none_file1";
    let file2 = "test_mv_arg_update_none_file2";
    let file1_content = "file1 content\n";
    let file2_content = "file2 content\n";

    at.write(file1, file1_content);
    at.write(file2, file2_content);

    ucmd.arg(file1)
        .arg(file2)
        .arg("--update=all")
        .succeeds()
        .no_output();

    assert_eq!(at.read(file2), file1_content);
}
// upstream: tests/by-util/test_mv.rs:1306
#[test]
fn test_mv_arg_update_older_dest_not_older() {
    let (at, mut ucmd) = at_and_ucmd!();

    let old = "test_mv_arg_update_none_file1";
    let new = "test_mv_arg_update_none_file2";
    let old_content = "file1 content\n";
    let new_content = "file2 content\n";

    let mut f = at.make_file(old);
    f.write_all(old_content.as_bytes()).unwrap();
    f.set_modified(std::time::UNIX_EPOCH).unwrap();

    at.write(new, new_content);

    ucmd.arg(old)
        .arg(new)
        .arg("--update=older")
        .succeeds()
        .no_output();

    assert_eq!(at.read(new), new_content);
}
// upstream: tests/by-util/test_mv.rs:1330
#[test]
fn test_mv_arg_update_none_then_all() {
    // take last if multiple update args are supplied,
    // update=all wins in this case
    let (at, mut ucmd) = at_and_ucmd!();

    let old = "test_mv_arg_update_none_then_all_file1";
    let new = "test_mv_arg_update_none_then_all_file2";
    let old_content = "old content\n";
    let new_content = "new content\n";

    let mut f = at.make_file(old);
    f.write_all(old_content.as_bytes()).unwrap();
    f.set_modified(std::time::UNIX_EPOCH).unwrap();

    at.write(new, new_content);

    ucmd.arg(old)
        .arg(new)
        .arg("--update=none")
        .arg("--update=all")
        .succeeds()
        .no_output();

    assert_eq!(at.read(new), "old content\n");
}
// upstream: tests/by-util/test_mv.rs:1357
#[test]
fn test_mv_arg_update_all_then_none() {
    // take last if multiple update args are supplied,
    // update=none wins in this case
    let (at, mut ucmd) = at_and_ucmd!();

    let old = "test_mv_arg_update_all_then_none_file1";
    let new = "test_mv_arg_update_all_then_none_file2";
    let old_content = "old content\n";
    let new_content = "new content\n";

    let mut f = at.make_file(old);
    f.write_all(old_content.as_bytes()).unwrap();
    f.set_modified(std::time::UNIX_EPOCH).unwrap();

    at.write(new, new_content);

    ucmd.arg(old)
        .arg(new)
        .arg("--update=all")
        .arg("--update=none")
        .succeeds()
        .no_output();

    assert_eq!(at.read(new), "new content\n");
}
// upstream: tests/by-util/test_mv.rs:1384
#[test]
fn test_mv_arg_update_older_dest_older() {
    let (at, mut ucmd) = at_and_ucmd!();

    let old = "test_mv_arg_update_none_file1";
    let new = "test_mv_arg_update_none_file2";
    let old_content = "file1 content\n";
    let new_content = "file2 content\n";

    let mut f = at.make_file(old);
    f.write_all(old_content.as_bytes()).unwrap();
    f.set_modified(std::time::UNIX_EPOCH).unwrap();

    at.write(new, new_content);

    ucmd.arg(new)
        .arg(old)
        .arg("--update=all")
        .succeeds()
        .no_output();

    assert_eq!(at.read(old), new_content);
}
// upstream: tests/by-util/test_mv.rs:1432
#[test]
fn test_mv_arg_update_short_overwrite() {
    // same as --update=older
    let (at, mut ucmd) = at_and_ucmd!();

    let old = "test_mv_arg_update_none_file1";
    let new = "test_mv_arg_update_none_file2";
    let old_content = "file1 content\n";
    let new_content = "file2 content\n";

    let mut f = at.make_file(old);
    f.write_all(old_content.as_bytes()).unwrap();
    f.set_modified(std::time::UNIX_EPOCH).unwrap();

    at.write(new, new_content);

    ucmd.arg(new).arg(old).arg("-u").succeeds().no_output();

    assert_eq!(at.read(old), new_content);
}
// upstream: tests/by-util/test_mv.rs:1453
#[test]
fn test_mv_arg_update_short_no_overwrite() {
    // same as --update=older
    let (at, mut ucmd) = at_and_ucmd!();

    let old = "test_mv_arg_update_none_file1";
    let new = "test_mv_arg_update_none_file2";
    let old_content = "file1 content\n";
    let new_content = "file2 content\n";

    let mut f = at.make_file(old);
    f.write_all(old_content.as_bytes()).unwrap();
    f.set_modified(std::time::UNIX_EPOCH).unwrap();

    at.write(new, new_content);

    ucmd.arg(old).arg(new).arg("-u").succeeds().no_output();

    assert_eq!(at.read(new), new_content);
}
// upstream: tests/by-util/test_mv.rs:1474
#[test]
fn test_mv_target_dir() {
    let (at, mut ucmd) = at_and_ucmd!();
    let dir = "test_mv_target_dir_dir";
    let file_a = "test_mv_target_dir_file_a";
    let file_b = "test_mv_target_dir_file_b";

    at.touch(file_a);
    at.touch(file_b);
    at.mkdir(dir);
    ucmd.arg("-t")
        .arg(dir)
        .arg(file_a)
        .arg(file_b)
        .succeeds()
        .no_stderr();

    assert!(!at.file_exists(file_a));
    assert!(!at.file_exists(file_b));
    assert!(at.file_exists(format!("{dir}/{file_a}")));
    assert!(at.file_exists(format!("{dir}/{file_b}")));
}
// upstream: tests/by-util/test_mv.rs:1497
#[test]
fn test_mv_target_dir_single_source() {
    let (at, mut ucmd) = at_and_ucmd!();
    let dir = "test_mv_target_dir_single_source_dir";
    let file = "test_mv_target_dir_single_source_file";

    at.touch(file);
    at.mkdir(dir);
    ucmd.arg("-t").arg(dir).arg(file).succeeds().no_stderr();

    assert!(!at.file_exists(file));
    assert!(at.file_exists(format!("{dir}/{file}")));
}
// upstream: tests/by-util/test_mv.rs:1511
#[test]
fn test_mv_overwrite_dir() {
    let (at, mut ucmd) = at_and_ucmd!();
    let dir_a = "test_mv_overwrite_dir_a";
    let dir_b = "test_mv_overwrite_dir_b";

    at.mkdir(dir_a);
    at.mkdir(dir_b);
    ucmd.arg("-T").arg(dir_a).arg(dir_b).succeeds().no_stderr();

    assert!(!at.dir_exists(dir_a));
    assert!(at.dir_exists(dir_b));
}
// upstream: tests/by-util/test_mv.rs:1525
#[test]
fn test_mv_no_target_dir_with_dest_not_existing() {
    let (at, mut ucmd) = at_and_ucmd!();
    let dir_a = "a";
    let dir_b = "b";

    at.mkdir(dir_a);
    ucmd.arg("-T").arg(dir_a).arg(dir_b).succeeds().no_output();

    assert!(!at.dir_exists(dir_a));
    assert!(at.dir_exists(dir_b));
}
// upstream: tests/by-util/test_mv.rs:1538
#[test]
fn test_mv_no_target_dir_with_dest_not_existing_and_ending_with_slash() {
    let (at, mut ucmd) = at_and_ucmd!();
    let dir_a = "a";
    let dir_b = "b/";

    at.mkdir(dir_a);
    ucmd.arg("-T").arg(dir_a).arg(dir_b).succeeds().no_output();

    assert!(!at.dir_exists(dir_a));
    assert!(at.dir_exists(dir_b));
}
// upstream: tests/by-util/test_mv.rs:1551
#[test]
fn test_mv_overwrite_nonempty_dir() {
    let (at, mut ucmd) = at_and_ucmd!();
    let dir_a = "test_mv_overwrite_nonempty_dir_a";
    let dir_b = "test_mv_overwrite_nonempty_dir_b";
    let dummy = "test_mv_overwrite_nonempty_dir_b/file";

    at.mkdir(dir_a);
    at.mkdir(dir_b);
    at.touch(dummy);
    // Verbose output for the move should not be shown on failure
    ucmd.arg("-vT")
        .arg(dir_a)
        .arg(dir_b)
        .fails()
        .stderr_contains("cannot overwrite");

    assert!(at.dir_exists(dir_a));
    assert!(at.dir_exists(dir_b));
}
// upstream: tests/by-util/test_mv.rs:1572
#[test]
fn test_mv_overwrite_nonempty_dir_into_dir() {
    let (at, mut ucmd) = at_and_ucmd!();
    let dir_a = "test_mv_overwrite_nonempty_dir_into_dir_a";
    let dir_b = "test_mv_overwrite_nonempty_dir_into_dir_b";
    let target_dir = format!("{dir_b}/{dir_a}");
    let dummy = format!("{target_dir}/file");

    at.mkdir(dir_a);
    at.mkdir(dir_b);
    at.mkdir(&target_dir);
    at.touch(&dummy);

    ucmd.arg(dir_a)
        .arg(dir_b)
        .fails()
        .stderr_contains("cannot overwrite");

    assert!(at.dir_exists(dir_a));
    assert!(at.dir_exists(dir_b));
}
// upstream: tests/by-util/test_mv.rs:1615
#[test]
fn test_mv_errors() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    let dir = "test_mv_errors_dir";
    let file_a = "test_mv_errors_file_a";
    let file_b = "test_mv_errors_file_b";
    at.mkdir(dir);
    at.touch(file_a);
    at.touch(file_b);

    // $ mv -T -t a b
    scene
        .ucmd()
        .arg("-T")
        .arg("-t")
        .arg(dir)
        .arg(file_a)
        .arg(file_b)
        .fails()
        // gvnix: clap's conflict text; the reference's is GNU's (measured:
        // `cargo xtask gnu-run mv -- -T -t a b`). Pinned as `mv-err-t-and-T`.
        .stderr_contains("cannot combine --target-directory (-t) and --no-target-directory (-T)");

    // $ at.touch file && at.mkdir dir
    // $ mv -T file dir
    scene
        .ucmd()
        .arg("-T")
        .arg(file_a)
        .arg(dir)
        .fails()
        .stderr_only(format!(
            "mv: cannot overwrite directory '{dir}' with non-directory\n"
        ));

    // $ at.mkdir dir && at.touch file
    // $ mv dir file
    scene
        .ucmd()
        .arg(dir)
        .arg(file_a)
        .fails()
        .stderr_only(format!(
            "mv: cannot overwrite non-directory '{file_a}' with directory '{dir}'\n"
        ));
}
// upstream: tests/by-util/test_mv.rs:1661
#[test]
fn test_mv_verbose() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    let dir = "test_mv_verbose_dir";
    let file_a = "test_mv_verbose_file_a";
    let file_b = "test_mv_verbose_file_b";
    at.mkdir(dir);
    at.touch(file_a);
    at.touch(file_b);

    scene
        .ucmd()
        .arg("-v")
        .arg(file_a)
        .arg(file_b)
        .succeeds()
        .stdout_only(format!("renamed '{file_a}' -> '{file_b}'\n"));

    // gvnix: upstream's second case is `-vb`, whose "(backup: 'b~')" half needs `--backup`
    // (card §3, refused). The in-scope half — `-f` over a read-only destination — is what
    // follows instead (measured: `cargo xtask gnu-run mv -- -f -v a b`); pinned as
    // `mv-f`.
    at.touch(file_a);
    scene
        .ucmd()
        .arg("-f")
        .arg("-v")
        .arg(file_a)
        .arg(file_b)
        .succeeds()
        .stdout_only(format!("renamed '{file_a}' -> '{file_b}'\n"));
}
// upstream: tests/by-util/test_mv.rs:1694
#[test]
#[cfg(any(target_os = "linux", target_os = "android"))] // mkdir does not support -m on windows. Freebsd doesn't return a permission error either.
// gvnix: upstream's `#[cfg(feature = "mkdir")]` gates on *its* feature flags. The `mkdir`
// this test drives is the applet, which `TestScenario::new("mkdir")` runs through
// `GVNIX_TEST_BIN` (`cargo xtask uutils-tests mv` builds a binary that links every
// applet), so the gate is not needed here.
fn test_mv_permission_error() {
    let scene = TestScenario::new("mkdir");
    let folder1 = "bar";
    let folder2 = "foo";
    let folder_to_move = "bar/foo";
    scene.ucmd().arg("-m444").arg(folder1).succeeds();
    scene.ucmd().arg("-m777").arg(folder2).succeeds();

    scene
        .ccmd("mv")
        .arg(folder2)
        .arg(folder_to_move)
        .fails()
        .stderr_contains("Permission denied");
}
// upstream: tests/by-util/test_mv.rs:1758
#[test]
fn test_mv_into_self_data() {
    let scene = TestScenario::new(util_name!());

    let at = &scene.fixtures;
    let sub_dir = "sub_folder";
    let file1 = "t1.test";
    let file2 = "sub_folder/t2.test";

    let file1_result_location = "sub_folder/t1.test";

    at.mkdir(sub_dir);
    at.touch(file1);
    at.touch(file2);

    scene
        .ucmd()
        .arg(file1)
        .arg(sub_dir)
        .arg(sub_dir)
        .fails_with_code(1);

    // sub_dir exists, file1 has been moved, file2 still exists.
    assert!(at.dir_exists(sub_dir));
    assert!(at.file_exists(file1_result_location));
    assert!(at.file_exists(file2));
    assert!(!at.file_exists(file1));
}
// upstream: tests/by-util/test_mv.rs:1815
/// gvnix: upstream writes this as an `#[rstest]` case list (`test_mv_directory_self`);
/// the same seven cases, unrolled (`#[rstest]` is not one of the crates an applet may
/// use, 04 §1). Every expectation is the reference's (`cargo xtask gnu-run mv -- …`);
/// upstream's own text differs in two of them — see UPSTREAM.md.
#[test]
fn test_mv_directory_self() {
    struct Case {
        dirs: &'static [&'static str],
        args: &'static [&'static str],
        expected_error: &'static str,
    }
    // gvnix: two of upstream's `#[case]` strings carry a trailing newline; the reference's
    // messages never do. The seven expected strings below are the reference's, each one
    // measured (`cargo xtask gnu-run mv -- <args>`), and they are upstream's words.
    let cases = [
        Case {
            dirs: &["mydir"],
            args: &["mydir/", "mydir/mydir_2/"],
            expected_error: "mv: cannot move 'mydir/' to a subdirectory of itself, 'mydir/mydir_2/'",
        },
        Case {
            dirs: &["mydir/mydir_2"],
            args: &["mydir", "mydir/mydir_2"],
            expected_error: "mv: cannot move 'mydir' to a subdirectory of itself, 'mydir/mydir_2/mydir'",
        },
        Case {
            dirs: &["mydir/mydir_2"],
            args: &["mydir/", "mydir/mydir_2/"],
            expected_error: "mv: cannot move 'mydir/' to a subdirectory of itself, 'mydir/mydir_2/mydir'",
        },
        Case {
            dirs: &["mydir", "mydir_2"],
            args: &["mydir/", "mydir_2/", "mydir_2/"],
            expected_error: "mv: cannot move 'mydir_2/' to a subdirectory of itself, 'mydir_2/mydir_2'",
        },
        Case {
            dirs: &["mydir"],
            args: &["mydir/", "mydir"],
            expected_error: "mv: cannot move 'mydir/' to a subdirectory of itself, 'mydir/mydir'",
        },
        Case {
            dirs: &["mydir"],
            args: &["-T", "mydir", "mydir"],
            expected_error: "mv: 'mydir' and 'mydir' are the same file",
        },
        Case {
            dirs: &["mydir"],
            args: &["mydir/", "mydir/../"],
            expected_error: "mv: 'mydir/' and 'mydir/../mydir' are the same file",
        },
    ];
    for c in cases {
        let scene = TestScenario::new(util_name!());
        let at = &scene.fixtures;
        for dir in c.dirs {
            at.mkdir_all(dir);
        }
        scene
            .ucmd()
            .args(c.args)
            .fails()
            .stderr_contains(c.expected_error);
    }
}

#[test]
fn test_mv_dir_into_dir_with_source_name_a_prefix_of_target_name() {
    let (at, mut ucmd) = at_and_ucmd!();
    let source = "test";
    let target = "test2";

    at.mkdir(source);
    at.mkdir(target);

    ucmd.arg(source).arg(target).succeeds().no_output();

    assert!(at.dir_exists(format!("{target}/{source}")));
}
// upstream: tests/by-util/test_mv.rs:1829
#[test]
fn test_mv_file_into_dir_where_both_are_files() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    at.touch("a");
    at.touch("b");
    scene
        .ucmd()
        .arg("a")
        .arg("b/")
        .fails()
        .stderr_contains("mv: cannot stat 'b/': Not a directory");
}
// upstream: tests/by-util/test_mv.rs:1843
#[test]
fn test_mv_seen_file() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.mkdir("a");
    at.mkdir("b");
    at.mkdir("c");
    at.write("a/f", "a");
    at.write("b/f", "b");

    let result = ts.ucmd().arg("a/f").arg("b/f").arg("c").fails();

    #[cfg(not(unix))]
    assert!(
        result
            .stderr_str()
            .contains("will not overwrite just-created 'c\\f' with 'b/f'")
    );
    #[cfg(unix)]
    assert!(
        result
            .stderr_str()
            .contains("will not overwrite just-created 'c/f' with 'b/f'")
    );

    // a/f has been moved into c/f
    assert!(at.plus("c").join("f").exists());
    // b/f still exists
    assert!(at.plus("b").join("f").exists());
    // a/f no longer exists
    assert!(!at.plus("a").join("f").exists());
}
// upstream: tests/by-util/test_mv.rs:1877
#[test]
fn test_mv_seen_multiple_files_to_directory() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.mkdir("a");
    at.mkdir("b");
    at.mkdir("c");
    at.write("a/f", "a");
    at.write("b/f", "b");
    at.write("b/g", "g");

    let result = ts.ucmd().arg("a/f").arg("b/f").arg("b/g").arg("c").fails();
    #[cfg(not(unix))]
    assert!(
        result
            .stderr_str()
            .contains("will not overwrite just-created 'c\\f' with 'b/f'")
    );
    #[cfg(unix)]
    assert!(
        result
            .stderr_str()
            .contains("will not overwrite just-created 'c/f' with 'b/f'")
    );

    assert!(!at.plus("a").join("f").exists());
    assert!(at.plus("b").join("f").exists());
    assert!(!at.plus("b").join("g").exists());
    assert!(at.plus("c").join("f").exists());
    assert!(at.plus("c").join("g").exists());
}
// upstream: tests/by-util/test_mv.rs:1910
#[test]
fn test_mv_dir_into_file_where_both_are_files() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    at.touch("a");
    at.touch("b");
    scene
        .ucmd()
        .arg("a/")
        .arg("b")
        .fails()
        .stderr_contains("mv: cannot stat 'a/': Not a directory");
}
// upstream: tests/by-util/test_mv.rs:1924
#[test]
fn test_mv_dir_into_path_slash() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    at.mkdir("a");
    scene.ucmd().arg("a").arg("e/").succeeds();
    assert!(at.dir_exists("e"));
    at.mkdir("b");
    at.mkdir("f");
    scene.ucmd().arg("b").arg("f/").succeeds();
    assert!(at.dir_exists("f/b"));
}
// upstream: tests/by-util/test_mv.rs:1979
#[test]
#[cfg(windows)]
fn test_move_should_not_fallback_to_copy() {
    use std::fs;
    use std::os::windows::fs::OpenOptionsExt;

    let (at, mut ucmd) = at_and_ucmd!();

    let locked_file = "a_file_is_locked";
    let locked_file_path = at.plus(locked_file);
    let file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .share_mode(
            uucore::windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ
                | uucore::windows_sys::Win32::Storage::FileSystem::FILE_SHARE_WRITE,
        )
        .open(locked_file_path);

    let target_file = "target_file";
    ucmd.arg(locked_file).arg(target_file).fails();

    assert!(at.file_exists(locked_file));
    assert!(!at.file_exists(target_file));

    drop(file);
}
// upstream: tests/by-util/test_mv.rs:2006
#[test]
#[cfg(unix)]
fn test_move_should_not_fallback_to_copy() {
    let (at, mut ucmd) = at_and_ucmd!();

    let readonly_dir = "readonly_dir";
    let locked_file = "readonly_dir/a_file_is_locked";
    at.mkdir(readonly_dir);
    at.touch(locked_file);
    at.set_mode(readonly_dir, 0o555);

    let target_file = "target_file";
    ucmd.arg(locked_file).arg(target_file).fails();

    assert!(at.file_exists(locked_file));
    assert!(!at.file_exists(target_file));
}
// upstream: tests/by-util/test_mv.rs:2048
// setuid/setgid must survive a cross-device move when ownership is
// preserved. The mover owns the file here, so the chown is a no-op and the
// bits are legitimate; only a failed chown justifies stripping them, and
// that needs a second uid, so it is exercised out of band rather than here.
#[test]
fn test_mv_inter_partition_keeps_setuid_when_ownership_preserved() {
    // gvnix: upstream imports these at the scope of the `mod` the test lives in; a
    // port keeps them where they are used.

    use std::fs;
    use std::fs::set_permissions;
    use std::os::unix::fs::PermissionsExt;

    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    at.write("src", "src contents");
    set_permissions(at.plus("src"), PermissionsExt::from_mode(0o6755))
        .expect("Unable to set setuid/setgid on src");

    let Some(other_fs_tempdir) = other_fs() else {
        // gvnix: `tempfile` is not a dependency of this project (card §11); the second
        // file system comes from the `other_fs` helper above, which is `None`
        // where there is none — the test then has nothing to check.
        return;
    };
    let dest = other_fs_tempdir.path().join("dest");

    scene
        .ucmd()
        .arg("src")
        .arg(dest.to_str().unwrap())
        .succeeds();

    let mode = fs::metadata(&dest)
        .expect("destination should exist")
        .permissions()
        .mode()
        & 0o7777;
    assert_eq!(
        mode, 0o6755,
        "setuid/setgid must be kept when ownership was preserved, got {mode:o}"
    );
}

// upstream: tests/by-util/test_mv.rs:2079
// Ensure that the copying code used in an inter-partition move unlinks the destination symlink.
#[test]
fn test_mv_unlinks_dest_symlink() {
    // gvnix: upstream imports these at the scope of the `mod` the test lives in; a
    // port keeps them where they are used.

    use std::fs;
    use std::fs::write;
    use std::os::unix::fs::symlink;

    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    // create a file in the current partition.
    at.write("src", "src contents");

    // create a folder in another partition.
    let Some(other_fs_tempdir) = other_fs() else {
        // gvnix: `tempfile` is not a dependency of this project (card §11); the second
        // file system comes from the `other_fs` helper above, which is `None`
        // where there is none — the test then has nothing to check.
        return;
    };

    // create a file inside that folder.
    let other_fs_file_path = other_fs_tempdir.path().join("other_fs_file");
    write(&other_fs_file_path, "other fs file contents").expect("Unable to write to other_fs_file");

    // create a symlink to the file inside the same directory.
    let symlink_path = other_fs_tempdir.path().join("symlink_to_file");
    symlink(&other_fs_file_path, &symlink_path).expect("Unable to create symlink_to_file");

    // mv src to symlink in another partition
    scene
        .ucmd()
        .arg("src")
        .arg(symlink_path.to_str().unwrap())
        .succeeds();

    // make sure that src got removed.
    assert!(!at.file_exists("src"));

    // make sure symlink got unlinked
    assert!(!symlink_path.is_symlink());

    // make sure that file contents in other_fs_file didn't change.
    assert_eq!(
        fs::read_to_string(&other_fs_file_path).expect("Unable to read other_fs_file"),
        "other fs file contents"
    );

    // make sure that src file contents got copied into new file created in symlink_path
    assert_eq!(
        fs::read_to_string(&symlink_path).expect("Unable to read other_fs_file"),
        "src contents"
    );
}

// upstream: tests/by-util/test_mv.rs:2128
// In an inter-partition move if unlinking the destination symlink fails, ensure
// that it would output the proper error message.
#[test]
fn test_mv_unlinks_dest_symlink_error_message() {
    // gvnix: upstream imports these at the scope of the `mod` the test lives in; a
    // port keeps them where they are used.

    use std::fs::set_permissions;
    use std::fs::write;
    use std::os::unix::fs::{PermissionsExt, symlink};

    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    at.write("src", "src contents");

    let Some(other_fs_tempdir) = other_fs() else {
        // gvnix: `tempfile` is not a dependency of this project (card §11); the second
        // file system comes from the `other_fs` helper above, which is `None`
        // where there is none — the test then has nothing to check.
        return;
    };
    let other_fs_file_path = other_fs_tempdir.path().join("other_fs_file");
    write(&other_fs_file_path, "other fs file contents").expect("Unable to write to other_fs_file");

    let symlink_path = other_fs_tempdir.path().join("symlink_to_file");
    symlink(&other_fs_file_path, &symlink_path).expect("Unable to create symlink_to_file");

    set_permissions(other_fs_tempdir.path(), PermissionsExt::from_mode(0o555))
        .expect("Unable to set permissions for temp directory");

    // mv src to symlink in another partition
    scene
        .ucmd()
        .arg("src")
        .arg(symlink_path.to_str().unwrap())
        .fails()
        .stderr_contains("inter-device move failed:")
        .stderr_contains("Permission denied");
}

// upstream: tests/by-util/test_mv.rs:2160
// Test that hardlinks are preserved when moving files across partitions
#[test]
#[cfg(unix)]
fn test_mv_preserves_hardlinks_across_partitions() {
    use std::fs;
    use std::os::unix::fs::MetadataExt;

    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    at.write("file1", "test content");
    at.hard_link("file1", "file2");

    let metadata1 = fs::metadata(at.plus("file1")).expect("Failed to get metadata for file1");
    let metadata2 = fs::metadata(at.plus("file2")).expect("Failed to get metadata for file2");
    assert_eq!(
        metadata1.ino(),
        metadata2.ino(),
        "Files should have same inode before move"
    );
    assert_eq!(
        metadata1.nlink(),
        2,
        "Files should have nlink=2 before move"
    );

    // Create a target directory in another partition (using /dev/shm which is typically tmpfs)
    let Some(other_fs_tempdir) = other_fs() else {
        // gvnix: `tempfile` is not a dependency of this project (card §11); the second
        // file system comes from the `other_fs` helper above, which is `None`
        // where there is none — the test then has nothing to check.
        return;
    };

    scene
        .ucmd()
        .arg("file1")
        .arg("file2")
        .arg(other_fs_tempdir.path().to_str().unwrap())
        .succeeds();

    assert!(!at.file_exists("file1"), "file1 should not exist in source");
    assert!(!at.file_exists("file2"), "file2 should not exist in source");

    let moved_file1 = other_fs_tempdir.path().join("file1");
    let moved_file2 = other_fs_tempdir.path().join("file2");
    assert!(moved_file1.exists(), "file1 should exist in destination");
    assert!(moved_file2.exists(), "file2 should exist in destination");

    let moved_metadata1 =
        fs::metadata(&moved_file1).expect("Failed to get metadata for moved file1");
    let moved_metadata2 =
        fs::metadata(&moved_file2).expect("Failed to get metadata for moved file2");

    assert_eq!(
        moved_metadata1.ino(),
        moved_metadata2.ino(),
        "Files should have same inode after cross-partition move (hardlinks preserved)"
    );
    assert_eq!(
        moved_metadata1.nlink(),
        2,
        "Files should have nlink=2 after cross-partition move"
    );

    // Verify content is preserved
    assert_eq!(
        fs::read_to_string(&moved_file1).expect("Failed to read moved file1"),
        "test content"
    );
    assert_eq!(
        fs::read_to_string(&moved_file2).expect("Failed to read moved file2"),
        "test content"
    );
}

// upstream: tests/by-util/test_mv.rs:2236
// Test that hardlinks are preserved even with multiple sets of hardlinked files
#[test]
#[cfg(unix)]
#[allow(clippy::too_many_lines)]
#[allow(clippy::similar_names)]
fn test_mv_preserves_multiple_hardlink_groups_across_partitions() {
    use std::fs;
    use std::fs::metadata;
    use std::os::unix::fs::MetadataExt;

    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    at.write("group1_file1", "content group 1");
    at.hard_link("group1_file1", "group1_file2");

    at.write("group2_file1", "content group 2");
    at.hard_link("group2_file1", "group2_file2");

    at.write("single_file", "single file content");

    let g1f1_meta = metadata(at.plus("group1_file1")).unwrap();
    let g1f2_meta = metadata(at.plus("group1_file2")).unwrap();
    let g2f1_meta = metadata(at.plus("group2_file1")).unwrap();
    let g2f2_meta = metadata(at.plus("group2_file2")).unwrap();
    let single_meta = metadata(at.plus("single_file")).unwrap();

    assert_eq!(
        g1f1_meta.ino(),
        g1f2_meta.ino(),
        "Group 1 files should have same inode"
    );
    assert_eq!(
        g2f1_meta.ino(),
        g2f2_meta.ino(),
        "Group 2 files should have same inode"
    );
    assert_ne!(
        g1f1_meta.ino(),
        g2f1_meta.ino(),
        "Different groups should have different inodes"
    );
    assert_eq!(single_meta.nlink(), 1, "Single file should have nlink=1");

    let Some(other_fs_tempdir) = other_fs() else {
        // gvnix: `tempfile` is not a dependency of this project (card §11); the second
        // file system comes from the `other_fs` helper above, which is `None`
        // where there is none — the test then has nothing to check.
        return;
    };

    scene
        .ucmd()
        .arg("group1_file1")
        .arg("group1_file2")
        .arg("group2_file1")
        .arg("group2_file2")
        .arg("single_file")
        .arg(other_fs_tempdir.path().to_str().unwrap())
        .succeeds();

    // Verify hardlinks are preserved for both groups
    let moved_g1f1 = other_fs_tempdir.path().join("group1_file1");
    let moved_g1f2 = other_fs_tempdir.path().join("group1_file2");
    let moved_g2f1 = other_fs_tempdir.path().join("group2_file1");
    let moved_g2f2 = other_fs_tempdir.path().join("group2_file2");
    let moved_single = other_fs_tempdir.path().join("single_file");

    let moved_g1f1_meta = metadata(&moved_g1f1).unwrap();
    let moved_g1f2_meta = metadata(&moved_g1f2).unwrap();
    let moved_g2f1_meta = metadata(&moved_g2f1).unwrap();
    let moved_g2f2_meta = metadata(&moved_g2f2).unwrap();
    let moved_single_meta = metadata(&moved_single).unwrap();

    assert_eq!(
        moved_g1f1_meta.ino(),
        moved_g1f2_meta.ino(),
        "Group 1 files should still be hardlinked after move"
    );
    assert_eq!(
        moved_g1f1_meta.nlink(),
        2,
        "Group 1 files should have nlink=2"
    );

    assert_eq!(
        moved_g2f1_meta.ino(),
        moved_g2f2_meta.ino(),
        "Group 2 files should still be hardlinked after move"
    );
    assert_eq!(
        moved_g2f1_meta.nlink(),
        2,
        "Group 2 files should have nlink=2"
    );

    assert_ne!(
        moved_g1f1_meta.ino(),
        moved_g2f1_meta.ino(),
        "Different groups should still have different inodes"
    );

    assert_eq!(
        moved_single_meta.nlink(),
        1,
        "Single file should still have nlink=1"
    );

    assert_eq!(fs::read_to_string(&moved_g1f1).unwrap(), "content group 1");
    assert_eq!(fs::read_to_string(&moved_g1f2).unwrap(), "content group 1");
    assert_eq!(fs::read_to_string(&moved_g2f1).unwrap(), "content group 2");
    assert_eq!(fs::read_to_string(&moved_g2f2).unwrap(), "content group 2");
    assert_eq!(
        fs::read_to_string(&moved_single).unwrap(),
        "single file content"
    );
}

// upstream: tests/by-util/test_mv.rs:2349
// Test hardlinks within directories being moved
#[test]
#[cfg(unix)]
fn test_mv_preserves_hardlinks_in_directories_across_partitions() {
    use std::fs;
    use std::fs::metadata;
    use std::os::unix::fs::MetadataExt;

    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    at.write("f", "file content");
    at.hard_link("f", "g");

    at.mkdir("a");
    at.mkdir("b");
    at.write("a/1", "directory file content");
    at.hard_link("a/1", "b/1");

    let f_meta = metadata(at.plus("f")).unwrap();
    let g_meta = metadata(at.plus("g")).unwrap();
    let a1_meta = metadata(at.plus("a/1")).unwrap();
    let b1_meta = metadata(at.plus("b/1")).unwrap();

    assert_eq!(
        f_meta.ino(),
        g_meta.ino(),
        "f and g should have same inode before move"
    );
    assert_eq!(f_meta.nlink(), 2, "f should have nlink=2 before move");
    assert_eq!(
        a1_meta.ino(),
        b1_meta.ino(),
        "a/1 and b/1 should have same inode before move"
    );
    assert_eq!(a1_meta.nlink(), 2, "a/1 should have nlink=2 before move");

    let Some(other_fs_tempdir) = other_fs() else {
        // gvnix: `tempfile` is not a dependency of this project (card §11); the second
        // file system comes from the `other_fs` helper above, which is `None`
        // where there is none — the test then has nothing to check.
        return;
    };

    scene
        .ucmd()
        .arg("f")
        .arg("g")
        .arg(other_fs_tempdir.path().to_str().unwrap())
        .succeeds();

    scene
        .ucmd()
        .arg("a")
        .arg("b")
        .arg(other_fs_tempdir.path().to_str().unwrap())
        .succeeds();

    let moved_f = other_fs_tempdir.path().join("f");
    let moved_g = other_fs_tempdir.path().join("g");
    let moved_f_metadata = metadata(&moved_f).unwrap();
    let moved_second_file_metadata = metadata(&moved_g).unwrap();

    assert_eq!(
        moved_f_metadata.ino(),
        moved_second_file_metadata.ino(),
        "f and g should have same inode after cross-partition move"
    );
    assert_eq!(
        moved_f_metadata.nlink(),
        2,
        "f should have nlink=2 after move"
    );

    // Verify directory files' hardlinks are preserved (the main test)
    let moved_dir_a_file = other_fs_tempdir.path().join("a/1");
    let moved_dir_second_file = other_fs_tempdir.path().join("b/1");
    let moved_dir_a_file_metadata = metadata(&moved_dir_a_file).unwrap();
    let moved_dir_second_file_metadata = metadata(&moved_dir_second_file).unwrap();

    assert_eq!(
        moved_dir_a_file_metadata.ino(),
        moved_dir_second_file_metadata.ino(),
        "a/1 and b/1 should have same inode after cross-partition directory move (hardlinks preserved)"
    );
    assert_eq!(
        moved_dir_a_file_metadata.nlink(),
        2,
        "a/1 should have nlink=2 after move"
    );

    assert_eq!(fs::read_to_string(&moved_f).unwrap(), "file content");
    assert_eq!(fs::read_to_string(&moved_g).unwrap(), "file content");
    assert_eq!(
        fs::read_to_string(&moved_dir_a_file).unwrap(),
        "directory file content"
    );
    assert_eq!(
        fs::read_to_string(&moved_dir_second_file).unwrap(),
        "directory file content"
    );
}

// upstream: tests/by-util/test_mv.rs:2451
// Test complex scenario with multiple hardlink groups across nested directories
#[test]
#[cfg(unix)]
#[allow(clippy::too_many_lines)]
#[allow(clippy::similar_names)]
fn test_mv_preserves_complex_hardlinks_across_nested_directories() {
    use std::fs;
    use std::fs::metadata;
    use std::os::unix::fs::MetadataExt;

    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    at.mkdir("dir1");
    at.mkdir("dir1/subdir1");
    at.mkdir("dir1/subdir2");
    at.mkdir("dir2");
    at.mkdir("dir2/subdir1");

    at.write("dir1/subdir1/file_a", "content A");
    at.hard_link("dir1/subdir1/file_a", "dir1/subdir2/file_a_link1");
    at.hard_link("dir1/subdir1/file_a", "dir2/subdir1/file_a_link2");

    at.write("dir1/file_b", "content B");
    at.hard_link("dir1/file_b", "dir2/file_b_link");

    at.write("dir1/subdir1/nested_file", "nested content");
    at.hard_link("dir1/subdir1/nested_file", "dir1/subdir2/nested_file_link");

    let orig_file_a_metadata = metadata(at.plus("dir1/subdir1/file_a")).unwrap();
    let orig_file_a_link1_metadata = metadata(at.plus("dir1/subdir2/file_a_link1")).unwrap();
    let orig_file_a_link2_metadata = metadata(at.plus("dir2/subdir1/file_a_link2")).unwrap();

    assert_eq!(orig_file_a_metadata.ino(), orig_file_a_link1_metadata.ino());
    assert_eq!(orig_file_a_metadata.ino(), orig_file_a_link2_metadata.ino());
    assert_eq!(
        orig_file_a_metadata.nlink(),
        3,
        "file_a group should have nlink=3"
    );

    let orig_file_b_metadata = metadata(at.plus("dir1/file_b")).unwrap();
    let orig_file_b_link_metadata = metadata(at.plus("dir2/file_b_link")).unwrap();
    assert_eq!(orig_file_b_metadata.ino(), orig_file_b_link_metadata.ino());
    assert_eq!(
        orig_file_b_metadata.nlink(),
        2,
        "file_b group should have nlink=2"
    );

    let nested_meta = metadata(at.plus("dir1/subdir1/nested_file")).unwrap();
    let nested_link_meta = metadata(at.plus("dir1/subdir2/nested_file_link")).unwrap();
    assert_eq!(nested_meta.ino(), nested_link_meta.ino());
    assert_eq!(
        nested_meta.nlink(),
        2,
        "nested file group should have nlink=2"
    );

    let Some(other_fs_tempdir) = other_fs() else {
        // gvnix: `tempfile` is not a dependency of this project (card §11); the second
        // file system comes from the `other_fs` helper above, which is `None`
        // where there is none — the test then has nothing to check.
        return;
    };

    scene
        .ucmd()
        .arg("dir1")
        .arg("dir2")
        .arg(other_fs_tempdir.path().to_str().unwrap())
        .succeeds();

    let moved_file_a = other_fs_tempdir.path().join("dir1/subdir1/file_a");
    let moved_file_a_link1 = other_fs_tempdir.path().join("dir1/subdir2/file_a_link1");
    let moved_file_a_link2 = other_fs_tempdir.path().join("dir2/subdir1/file_a_link2");

    let final_file_a_metadata = metadata(&moved_file_a).unwrap();
    let final_file_a_link1_metadata = metadata(&moved_file_a_link1).unwrap();
    let final_file_a_link2_metadata = metadata(&moved_file_a_link2).unwrap();

    assert_eq!(
        final_file_a_metadata.ino(),
        final_file_a_link1_metadata.ino(),
        "file_a hardlinks should be preserved"
    );
    assert_eq!(
        final_file_a_metadata.ino(),
        final_file_a_link2_metadata.ino(),
        "file_a hardlinks should be preserved across directories"
    );
    assert_eq!(
        final_file_a_metadata.nlink(),
        3,
        "file_a group should still have nlink=3"
    );

    let moved_file_b = other_fs_tempdir.path().join("dir1/file_b");
    let moved_file_b_hardlink = other_fs_tempdir.path().join("dir2/file_b_link");
    let final_file_b_metadata = metadata(&moved_file_b).unwrap();
    let final_file_b_hardlink_metadata = metadata(&moved_file_b_hardlink).unwrap();

    assert_eq!(
        final_file_b_metadata.ino(),
        final_file_b_hardlink_metadata.ino(),
        "file_b hardlinks should be preserved"
    );
    assert_eq!(
        final_file_b_metadata.nlink(),
        2,
        "file_b group should still have nlink=2"
    );

    let moved_nested = other_fs_tempdir.path().join("dir1/subdir1/nested_file");
    let moved_nested_link = other_fs_tempdir
        .path()
        .join("dir1/subdir2/nested_file_link");
    let moved_nested_meta = metadata(&moved_nested).unwrap();
    let moved_nested_link_meta = metadata(&moved_nested_link).unwrap();

    assert_eq!(
        moved_nested_meta.ino(),
        moved_nested_link_meta.ino(),
        "nested file hardlinks should be preserved"
    );
    assert_eq!(
        moved_nested_meta.nlink(),
        2,
        "nested file group should still have nlink=2"
    );

    assert_eq!(fs::read_to_string(&moved_file_a).unwrap(), "content A");
    assert_eq!(
        fs::read_to_string(&moved_file_a_link1).unwrap(),
        "content A"
    );
    assert_eq!(
        fs::read_to_string(&moved_file_a_link2).unwrap(),
        "content A"
    );
    assert_eq!(fs::read_to_string(&moved_file_b).unwrap(), "content B");
    assert_eq!(
        fs::read_to_string(&moved_file_b_hardlink).unwrap(),
        "content B"
    );
    assert_eq!(fs::read_to_string(&moved_nested).unwrap(), "nested content");
    assert_eq!(
        fs::read_to_string(&moved_nested_link).unwrap(),
        "nested content"
    );
}

// upstream: tests/by-util/test_mv.rs:2597
#[test]
// gvnix: ignored for the same reason as `test_special_file_different_filesystem` above:
// re-creating a FIFO on the other device needs `mknod`, which `AuthFs` does not offer
// (applets/mv/CONTRACT_REQUEST.md). The rest of what this test checks — a directory
// moved across devices, with the ordinary file in it — is covered by
// `test_mv_preserves_hardlinks_in_directories_across_partitions` and the golden case
// `mv-cross-device-dir` … which this file cannot express, so see the unit tests in
// `src/run.rs` (`cross_device_directory_copy_announces_like_gnu`).
#[ignore = "requires mknod on a second file system"]
#[cfg(unix)]
fn test_mv_dir_with_fifo_across_partitions() {
    use std::os::unix::fs::FileTypeExt;

    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    at.mkdir("dir");
    at.mkfifo("dir/fifo");

    let Some(other_fs_tempdir) = other_fs() else {
        // gvnix: `tempfile` is not a dependency of this project (card §11); the second
        // file system comes from the `other_fs` helper above, which is `None`
        // where there is none — the test then has nothing to check.
        return;
    };

    scene
        .ucmd()
        .arg("dir")
        .arg(other_fs_tempdir.path().to_str().unwrap())
        .succeeds()
        .no_output();

    assert!(!at.dir_exists("dir"));
    let moved_fifo = other_fs_tempdir.path().join("dir/fifo");
    assert!(moved_fifo.symlink_metadata().unwrap().file_type().is_fifo());
}

// upstream: tests/by-util/test_mv.rs:2630
// A symlink pointing at a hardlinked sibling must not be mistaken for a
// member of that hardlink group. Keying the inode map on metadata() (which
// follows symlinks) instead of symlink_metadata() made mv "preserve" the
// hardlink by linking the regular files to the copied *symlink*, leaving
// self-referential symlinks and destroying the content.
#[test]
#[cfg(unix)]
fn test_mv_symlink_to_hardlinked_sibling_across_partitions() {
    use std::fs;
    use std::os::unix::fs::MetadataExt;

    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    at.mkdir("dir");
    at.write("dir/realfile", "important data");
    at.hard_link("dir/realfile", "dir/realfile2");
    // Two symlinks so the test does not depend on readdir order: one sorts
    // before the hardlink group, one after.
    at.relative_symlink_file("realfile", "dir/aaa_link");
    at.relative_symlink_file("realfile", "dir/zzz_link");

    let Some(other_fs_tempdir) = other_fs() else {
        // gvnix: `tempfile` is not a dependency of this project (card §11); the second
        // file system comes from the `other_fs` helper above, which is `None`
        // where there is none — the test then has nothing to check.
        return;
    };

    scene
        .ucmd()
        .arg("dir")
        .arg(other_fs_tempdir.path().to_str().unwrap())
        .succeeds()
        .no_output();

    let moved_dir = other_fs_tempdir.path().join("dir");
    let moved_realfile = moved_dir.join("realfile");
    let moved_realfile2 = moved_dir.join("realfile2");

    for file in [&moved_realfile, &moved_realfile2] {
        assert!(
            file.symlink_metadata().unwrap().file_type().is_file(),
            "{} should still be a regular file, not a symlink",
            file.display()
        );
        assert_eq!(
            fs::read_to_string(file).unwrap(),
            "important data",
            "{} lost its content",
            file.display()
        );
    }

    let realfile_metadata = fs::metadata(&moved_realfile).unwrap();
    assert_eq!(
        realfile_metadata.ino(),
        fs::metadata(&moved_realfile2).unwrap().ino(),
        "realfile and realfile2 should still be hardlinked"
    );
    assert_eq!(
        realfile_metadata.nlink(),
        2,
        "the hardlink group should not have gained the symlinks"
    );

    for link in ["aaa_link", "zzz_link"] {
        let moved_link = moved_dir.join(link);
        assert!(
            moved_link
                .symlink_metadata()
                .unwrap()
                .file_type()
                .is_symlink(),
            "{link} should still be a symlink"
        );
        assert_eq!(
            fs::read_link(&moved_link).unwrap(),
            std::path::Path::new("realfile"),
            "{link} should still point at realfile"
        );
    }
}

// upstream: tests/by-util/test_mv.rs:2704
#[test]
fn test_mv_error_msg_with_multiple_sources_that_does_not_exist() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    at.mkdir("d");
    scene
        .ucmd()
        .arg("a")
        .arg("b/")
        .arg("d")
        .fails()
        .stderr_contains("mv: cannot stat 'a': No such file or directory")
        .stderr_contains("mv: cannot stat 'b/': No such file or directory");
}
// upstream: tests/by-util/test_mv.rs:2721
#[test]
#[cfg(all(unix, not(target_os = "android")))]
fn test_mv_hardlink_preservation() {
    let (at, mut ucmd) = at_and_ucmd!();

    at.write("file1", "test content");
    at.hard_link("file1", "file2");
    at.mkdir("target");

    ucmd.arg("file1")
        .arg("file2")
        .arg("target")
        .succeeds()
        .no_stderr();

    assert!(at.file_exists("target/file1"));
    assert!(at.file_exists("target/file2"));
}
// upstream: tests/by-util/test_mv.rs:2766
#[test]
#[cfg(all(unix, not(target_os = "android")))]
fn test_mv_mixed_hardlinks_and_regular_files() {
    use std::fs::metadata;
    use std::os::unix::fs::MetadataExt;

    let (at, mut ucmd) = at_and_ucmd!();

    // Create a mix of hardlinked and regular files
    at.write("hardlink1", "hardlink content");
    at.hard_link("hardlink1", "hardlink2");
    at.write("regular1", "regular content");
    at.write("regular2", "regular content 2");

    at.mkdir("target");

    // Move all files (hardlinks automatically preserved)
    ucmd.arg("hardlink1")
        .arg("hardlink2")
        .arg("regular1")
        .arg("regular2")
        .arg("target")
        .succeeds();

    // Verify all files moved
    assert!(at.file_exists("target/hardlink1"));
    assert!(at.file_exists("target/hardlink2"));
    assert!(at.file_exists("target/regular1"));
    assert!(at.file_exists("target/regular2"));

    // Verify hardlinks are preserved (on same filesystem)
    let h1_meta = metadata(at.plus("target/hardlink1")).unwrap();
    let h2_meta = metadata(at.plus("target/hardlink2")).unwrap();
    let r1_meta = metadata(at.plus("target/regular1")).unwrap();
    let r2_meta = metadata(at.plus("target/regular2")).unwrap();

    // Hardlinked files should have same inode if on same filesystem
    if h1_meta.dev() == h2_meta.dev() {
        assert_eq!(h1_meta.ino(), h2_meta.ino());
    }

    // Regular files should have different inodes
    assert_ne!(r1_meta.ino(), r2_meta.ino());
}
// upstream: tests/by-util/test_mv.rs:2812
#[cfg(not(windows))]
// gvnix: kept ignored, for a second reason as well as upstream's: moving a FIFO between
// devices means re-creating it there, and `AuthFs` has no `mknod` (CONTRACT_REQUEST.md;
// NOTES.md "A special file cannot be re-created"). We report GNU's
// `cannot create fifo …: Operation not permitted` and fail, where the reference succeeds.
#[ignore = "requires access to a different filesystem, and mknod on it"]
#[test]
fn test_special_file_different_filesystem() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.mkfifo("f");
    // TODO Use `TestScenario::mount_temp_fs()` for this purpose and
    // un-ignore this test.
    // gvnix: upstream writes this fixture to the fixed name `/dev/shm/tmp` and
    // unwraps a `create_dir`/`remove_dir_all` around it: two runs of this file
    // collide on that name, and a failing assertion leaves it behind (review
    // round 1, FINDING 2). `other_fs()` is the same second device under a
    // pid-unique name, taken down by its guard when the test is done.
    let Some(other) = other_fs() else {
        return;
    };
    let dest = other.path();
    ucmd.arg("f").arg(dest).succeeds().no_output();
    assert!(!at.file_exists("f"));
    assert!(dest.join("f").exists());
}
// upstream: tests/by-util/test_mv.rs:2829
#[test]
#[cfg(target_os = "linux")]
fn test_mv_cross_device_permission_denied() {
    use gvnix_test::util::TestScenario;
    use std::fs::{set_permissions, write};
    use std::os::unix::fs::PermissionsExt;

    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    at.write("k", "source content");

    let Some(other_fs_tempdir) = other_fs() else {
        return;
    };

    let target_file_path = other_fs_tempdir.path().join("k");
    write(&target_file_path, "target content").expect("Unable to write target file");

    // Remove write permissions from the directory to cause permission denied
    set_permissions(other_fs_tempdir.path(), PermissionsExt::from_mode(0o555))
        .expect("Unable to set directory permissions");

    // Attempt to move file to the other filesystem
    // This should fail with a permission denied error
    let result = scene
        .ucmd()
        .arg("-f")
        .arg("k")
        .arg(target_file_path.to_str().unwrap())
        .fails();

    // Check that it contains permission denied and references the file
    // The exact format may vary but should contain these key elements
    let stderr = result.stderr_str();
    assert!(stderr.contains("Permission denied") || stderr.contains("permission denied"));

    set_permissions(other_fs_tempdir.path(), PermissionsExt::from_mode(0o755))
        .expect("Unable to restore directory permissions");
}
// upstream: tests/by-util/test_mv.rs:2877
#[test]
#[cfg(target_os = "linux")]
fn test_mv_cross_device_refuses_planted_symlink_dest() {
    use gvnix_test::util::TestScenario;
    use std::os::unix::fs::symlink;

    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    at.write("payload", "PAYLOAD_FROM_SRC");

    let Some(dst_dir) = other_fs() else {
        return;
    };
    let victim = dst_dir.path().join("victim");
    std::fs::write(&victim, "PROTECTED_DATA").expect("write victim");
    let target = dst_dir.path().join("target");
    symlink(&victim, &target).expect("plant symlink");

    // mv replaces the symlink at `target` with a fresh regular file. The
    // important invariant is that `victim` is never opened for write.
    scene
        .ucmd()
        .arg("-f")
        .arg("payload")
        .arg(target.to_str().unwrap())
        .succeeds();

    assert_eq!(
        std::fs::read_to_string(&victim).expect("victim still readable"),
        "PROTECTED_DATA",
        "cross-device mv must not write through a planted symlink at dest"
    );
}
// upstream: tests/by-util/test_mv.rs:2916
#[test]
#[cfg(target_os = "linux")]
fn test_mv_cross_device_dir_refuses_symlink_at_recreated_dest() {
    use gvnix_test::util::TestScenario;

    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    let Some(src_dir) = other_fs() else {
        return;
    };
    let src = src_dir.path().join("srcdir");
    std::fs::create_dir(&src).expect("create src");
    std::fs::write(src.join("payload"), "PAYLOAD_FROM_SRC").expect("write payload");

    at.mkdir("victim");
    at.write("victim/guard", "PROTECTED_DATA");
    at.symlink_dir("victim", "target");

    // Whether this succeeds or fails, the invariant is that nothing from the
    // source is written inside `victim`.
    scene
        .ucmd()
        .arg("-T")
        .arg(src.to_str().unwrap())
        .arg("target")
        .run();

    assert!(
        !at.file_exists("victim/payload"),
        "cross-device dir move escaped the destination through a symlink"
    );
    assert_eq!(at.read("victim/guard"), "PROTECTED_DATA");
}
// upstream: tests/by-util/test_mv.rs:3007
#[test]
fn test_mv_error_usage_display_missing_arg() {
    // gvnix: upstream asserts clap's usage block ("error: the following required
    // arguments were not provided: <files>..."). The reference prints no usage block for
    // a missing operand (measured: `cargo xtask gnu-run mv -- --target-directory=.`);
    // the same bytes are pinned by the golden case `mv-err-missing-operand`.
    new_ucmd!()
        .arg("--target-directory=.")
        .fails()
        .code_is(1)
        .stderr_only("mv: missing file operand\nTry 'mv --help' for more information.\n");
}

// upstream: tests/by-util/test_mv.rs:3019
#[test]
fn test_mv_error_usage_display_too_few() {
    // gvnix: same as the test above — the reference's wording (measured:
    // `cargo xtask gnu-run mv -- file1`), not clap's.
    new_ucmd!()
        .arg("file1")
        .fails()
        .code_is(1)
        .stderr_only(
            "mv: missing destination file operand after 'file1'\nTry 'mv --help' for more information.\n",
        );
}

// upstream: tests/by-util/test_mv.rs:3031
#[test]
#[cfg(target_os = "linux")]
fn test_mv_verbose_directory_recursive() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    at.mkdir("mv-dir");
    at.mkdir("mv-dir/a");
    at.mkdir("mv-dir/a/b");
    at.mkdir("mv-dir/a/b/c");
    at.mkdir("mv-dir/d");
    at.mkdir("mv-dir/d/e");
    at.mkdir("mv-dir/d/e/f");
    at.touch("mv-dir/a/b/c/file1");
    at.touch("mv-dir/d/e/f/file2");

    // Force cross-filesystem move using /dev/shm (tmpfs)
    let Some(target_dir) = other_fs() else {
        return;
    };
    let target_path = target_dir.path().to_str().unwrap();

    let result = scene
        .ucmd()
        .arg("--verbose")
        .arg("mv-dir")
        .arg(target_path)
        .succeeds();

    // Check that the directory structure was moved
    assert!(!at.dir_exists("mv-dir"));
    assert!(target_dir.path().join("mv-dir").exists());
    assert!(target_dir.path().join("mv-dir/a").exists());
    assert!(target_dir.path().join("mv-dir/a/b").exists());
    assert!(target_dir.path().join("mv-dir/a/b/c").exists());
    assert!(target_dir.path().join("mv-dir/d").exists());
    assert!(target_dir.path().join("mv-dir/d/e").exists());
    assert!(target_dir.path().join("mv-dir/d/e/f").exists());
    assert!(target_dir.path().join("mv-dir/a/b/c/file1").exists());
    assert!(target_dir.path().join("mv-dir/d/e/f/file2").exists());

    let stdout = result.stdout_str();

    // With a cross-filesystem move there MUST be recursive verbose output.
    // gvnix: upstream announces every directory as `'src' -> 'dst'`; the reference
    // announces a created directory by its own name (`src/copy.c:3006-3009`) and only
    // files as `copied 'src' -> 'dst'`, then `rm`'s removals (measured:
    // `mv -v mv-dir /dev/shm/…`). UPSTREAM.md, "Upstream bugs found" 4.
    let dest = target_dir.path().join("mv-dir");
    for d in ["", "/a", "/a/b", "/a/b/c", "/d", "/d/e", "/d/e/f"] {
        assert!(
            stdout.contains(&format!("created directory '{}{d}'", dest.display())),
            "no `created directory` line for {d:?}: {stdout}"
        );
    }
    for f in ["a/b/c/file1", "d/e/f/file2"] {
        assert!(
            stdout.contains(&format!("copied 'mv-dir/{f}' -> '{}/{f}'", dest.display())),
            "no `copied` line for {f:?}: {stdout}"
        );
    }
    assert!(stdout.contains(&format!("removed 'mv-dir/{f}'", f = "a/b/c/file1")));
    assert!(stdout.contains("removed directory 'mv-dir/d/e'"));
}
// upstream: tests/by-util/test_mv.rs:3086
// gvnix: verbatim. It is NOT an `-i` test: no option at all, and the question is the
// one `mv` asks for a destination the user cannot write (copy.c:2070-2074, card §2's
// last row since api-0.79). The pty is real: `gvnix-test` gives the child a slave of
// `openpty` (crates/gvnix-test/src/util.rs:2066-2085), which is what
// `ParseCtx::stdin_tty` and `registry.rs:295` look at.
#[cfg(unix)]
#[test]
fn test_mv_prompt_unwriteable_file_when_using_tty() {
    let (at, mut ucmd) = at_and_ucmd!();

    at.touch("source");
    at.touch("target");
    at.set_mode("target", 0o000);

    ucmd.arg("source")
        .arg("target")
        .terminal_sim_stdio(TerminalSimulation {
            stdin: true,
            stdout: false,
            stderr: false,
            ..Default::default()
        })
        .pipe_in("n\n")
        .fails()
        .stderr_contains("replace 'target', overriding mode 0000");

    assert!(at.file_exists("source"));
}

// upstream: tests/by-util/test_mv.rs:3110
#[cfg(unix)]
#[test]
fn test_mv_force_no_prompt_unwriteable_file() {
    let (at, mut ucmd) = at_and_ucmd!();

    at.touch("source_f");
    at.touch("target_f");
    at.set_mode("target_f", 0o000);

    ucmd.arg("-f")
        .arg("source_f")
        .arg("target_f")
        .terminal_sim_stdio(TerminalSimulation {
            stdin: true,
            stdout: false,
            stderr: false,
            ..Default::default()
        })
        .succeeds()
        .no_stderr();

    assert!(!at.file_exists("source_f"));
    assert!(at.file_exists("target_f"));
}
// upstream: tests/by-util/test_mv.rs:3135
#[cfg(unix)]
#[test]
fn test_mv_no_prompt_unwriteable_file_with_no_tty() {
    let (at, mut ucmd) = at_and_ucmd!();

    at.touch("source_notty");
    at.touch("target_notty");
    at.set_mode("target_notty", 0o000);

    ucmd.arg("source_notty")
        .arg("target_notty")
        .succeeds()
        .no_stderr();

    assert!(!at.file_exists("source_notty"));
    assert!(at.file_exists("target_notty"));
}
// upstream: tests/by-util/test_mv.rs:3237
#[test]
#[cfg(target_os = "linux")]
fn test_mv_cross_device_symlink_onto_existing() {
    use std::fs;
    use std::os::unix::fs::symlink;

    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    symlink("/etc/passwd", at.plus("src_link")).expect("Failed to create source symlink");

    let Some(other_fs_tempdir) = other_fs() else {
        return;
    };
    let dst_path = other_fs_tempdir.path().join("dst_exists");
    fs::write(&dst_path, "placeholder").expect("Failed to write placeholder dst");

    scene
        .ucmd()
        .arg(at.plus_as_string("src_link"))
        .arg(dst_path.to_str().unwrap())
        .succeeds()
        .no_stderr();

    assert!(
        dst_path.is_symlink(),
        "dst_exists should now be a symlink after the cross-device move"
    );
    assert_eq!(
        fs::read_link(&dst_path).expect("read_link failed"),
        Path::new("/etc/passwd"),
    );
    assert!(
        !at.symlink_exists("src_link"),
        "source symlink should be gone"
    );
}
// upstream: tests/by-util/test_mv.rs:3277
#[test]
#[cfg(target_os = "linux")]
fn test_mv_cross_device_symlink_onto_existing_dir() {
    use std::fs;
    use std::os::unix::fs::symlink;

    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    symlink("/etc/passwd", at.plus("src_link")).expect("Failed to create source symlink");

    let Some(other_fs_tempdir) = other_fs() else {
        return;
    };
    let dst_dir = other_fs_tempdir.path().join("dst_dir");
    fs::create_dir(&dst_dir).expect("Failed to create destination directory");
    fs::write(dst_dir.join("guard"), "preserved").expect("Failed to write guard file");

    scene
        .ucmd()
        .arg("-T")
        .arg(at.plus_as_string("src_link"))
        .arg(dst_dir.to_str().unwrap())
        .fails();

    assert!(
        dst_dir.is_dir(),
        "destination directory must still exist after failed mv"
    );
    assert!(
        dst_dir.join("guard").is_file(),
        "destination directory contents must be untouched"
    );
    assert!(
        at.symlink_exists("src_link"),
        "source symlink must not be removed when mv fails"
    );
}
// upstream: tests/by-util/test_mv.rs:3318
#[test]
#[cfg(target_os = "linux")]
fn test_mv_cross_device_symlink_preserved() {
    use std::fs;
    use std::os::unix::fs::symlink;

    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    // Create a directory with a symlink to /etc inside
    at.mkdir("src_dir");
    at.write("src_dir/local.txt", "local content");
    symlink("/etc", at.plus("src_dir/etc_link")).expect("Failed to create symlink");

    assert!(at.is_symlink("src_dir/etc_link"));

    // Force cross-filesystem move using /dev/shm (tmpfs)
    let Some(target_dir) = other_fs() else {
        return;
    };
    let target_path = target_dir.path().join("dst_dir");

    scene
        .ucmd()
        .arg("src_dir")
        .arg(target_path.to_str().unwrap())
        .succeeds()
        .no_stderr();

    assert!(!at.dir_exists("src_dir"));

    // Verify the symlink was preserved (not expanded)
    let moved_symlink = target_path.join("etc_link");
    assert!(
        moved_symlink.is_symlink(),
        "etc_link should still be a symlink after cross-device move"
    );
    assert_eq!(
        fs::read_link(&moved_symlink).expect("Failed to read symlink"),
        Path::new("/etc"),
        "symlink should still point to /etc"
    );

    assert!(target_path.join("local.txt").exists());
}
// upstream: tests/by-util/test_mv.rs:3365
#[test]
#[cfg(target_os = "linux")]
fn test_mv_cross_device_broken_symlink_preserved() {
    use std::fs;
    use std::os::unix::fs::symlink;

    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    // Create a directory with a broken symlink inside
    at.mkdir("src_dir");
    symlink("/nonexistent/path", at.plus("src_dir/broken_link"))
        .expect("Failed to create broken symlink");

    assert!(at.is_symlink("src_dir/broken_link"));
    assert!(!at.file_exists("src_dir/broken_link"));

    // Force cross-filesystem move using /dev/shm (tmpfs)
    let Some(target_dir) = other_fs() else {
        return;
    };
    let target_path = target_dir.path().join("dst_dir");

    scene
        .ucmd()
        .arg("src_dir")
        .arg(target_path.to_str().unwrap())
        .succeeds()
        .no_stderr();

    assert!(!at.dir_exists("src_dir"));

    let moved_symlink = target_path.join("broken_link");
    assert!(
        moved_symlink.is_symlink(),
        "broken_link should still be a symlink after cross-device move"
    );
    assert_eq!(
        fs::read_link(&moved_symlink).expect("Failed to read broken symlink"),
        Path::new("/nonexistent/path"),
        "broken symlink should still point to its original (nonexistent) target"
    );
}
// upstream: tests/by-util/test_mv.rs:3410
#[test]
#[cfg(target_os = "linux")]
fn test_mv_cross_device_file_symlink_preserved() {
    use std::fs;
    use std::os::unix::fs::symlink;

    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    // Create a directory with a file and a symlink to it
    at.mkdir("src_dir");
    at.write("src_dir/target.txt", "target content");
    symlink(at.plus("src_dir/target.txt"), at.plus("src_dir/file_link"))
        .expect("Failed to create file symlink");

    assert!(at.is_symlink("src_dir/file_link"));

    // Force cross-filesystem move using /dev/shm (tmpfs)
    let Some(target_dir) = other_fs() else {
        return;
    };
    let target_path = target_dir.path().join("dst_dir");

    scene
        .ucmd()
        .arg("src_dir")
        .arg(target_path.to_str().unwrap())
        .succeeds()
        .no_stderr();

    assert!(!at.dir_exists("src_dir"));

    // Verify the symlink was preserved (not expanded)
    let moved_symlink = target_path.join("file_link");
    assert!(
        moved_symlink.is_symlink(),
        "file_link should still be a symlink after cross-device move"
    );

    // Verify the target file was also moved
    let moved_target = target_path.join("target.txt");
    assert!(moved_target.exists());
    assert_eq!(
        fs::read_to_string(&moved_target).expect("Failed to read target file"),
        "target content"
    );
}

// upstream: tests/by-util/test_mv.rs:3459
/// Find a supplementary group that differs from `current`.
/// Non-root users can chgrp to any group they belong to.
#[cfg(target_os = "linux")]
fn find_other_group(current: u32) -> Option<u32> {
    gvnix_test::nix::unistd::getgroups()
        .ok()?
        .iter()
        .find_map(|group| {
            let gid = group.as_raw();
            (gid != current).then_some(gid)
        })
}

// upstream: tests/by-util/test_mv.rs:3471
/// Test that group ownership is preserved during cross-device file moves.
/// Uses chgrp to a supplementary group (no root needed).
/// See https://github.com/uutils/coreutils/issues/9714
#[test]
#[cfg(target_os = "linux")]
fn test_mv_cross_device_preserves_ownership() {
    use std::fs;
    use std::os::unix::fs::MetadataExt;

    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    at.write("owned_file", "owned content");
    let file_path = at.plus("owned_file");

    let original_meta = fs::metadata(&file_path).expect("Failed to get metadata");
    let Some(other_gid) = find_other_group(original_meta.gid()) else {
        println!("SKIPPED: no supplementary group available for chgrp");
        return;
    };

    // chgrp to a different group (non-root users can do this for their own groups)
    // gvnix: upstream's `uucore::perms::wrap_chown` is the same `chown` through the `nix`
    // crate `gvnix-test` re-exports (crates/gvnix-test/src/lib.rs:27).
    let _ = &original_meta;
    gvnix_test::nix::unistd::chown(
        &file_path,
        None,
        Some(gvnix_test::nix::unistd::Gid::from_raw(other_gid)),
    )
    .expect("Failed to chgrp file");

    let meta = fs::metadata(&file_path).expect("Failed to get metadata");
    assert_eq!(meta.gid(), other_gid, "chgrp should have changed the gid");

    // Force cross-filesystem move using /dev/shm (tmpfs)
    let Some(target_dir) = other_fs() else {
        // gvnix: `tempfile` is not a dependency here (card §11); the second file
        // system comes from `other_fs` above, which is `None` where there is none.
        return;
    };
    let target_file = target_dir.path().join("owned_file");

    scene
        .ucmd()
        .arg("owned_file")
        .arg(target_file.to_str().unwrap())
        .succeeds()
        .no_stderr();

    let moved_meta = fs::metadata(&target_file).expect("Failed to get metadata of moved file");
    assert_eq!(
        moved_meta.gid(),
        other_gid,
        "gid should be preserved after cross-device move (expected {other_gid}, got {})",
        moved_meta.gid()
    );
    assert_eq!(
        moved_meta.uid(),
        meta.uid(),
        "uid should be preserved after cross-device move"
    );
}

// upstream: tests/by-util/test_mv.rs:3533
/// Test that group ownership is preserved for files inside directories during cross-device moves.
/// Uses chgrp to a supplementary group (no root needed).
/// See https://github.com/uutils/coreutils/issues/9714
#[test]
#[cfg(target_os = "linux")]
fn test_mv_cross_device_preserves_ownership_recursive() {
    use std::fs;
    use std::os::unix::fs::MetadataExt;

    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    at.mkdir("owned_dir");
    at.mkdir("owned_dir/sub");
    at.write("owned_dir/file1", "content1");
    at.write("owned_dir/sub/file2", "content2");

    let dir_meta = fs::metadata(at.plus("owned_dir")).expect("Failed to get metadata");
    let Some(other_gid) = find_other_group(dir_meta.gid()) else {
        println!("SKIPPED: no supplementary group available for chgrp");
        return;
    };

    // chgrp all entries to a different group
    for path in &[
        "owned_dir",
        "owned_dir/sub",
        "owned_dir/file1",
        "owned_dir/sub/file2",
    ] {
        let p = at.plus(path);
        // gvnix: upstream calls its own `uucore::perms::wrap_chown`; the same `chown`
        // through the `nix` crate `gvnix-test` re-exports
        // (`crates/gvnix-test/src/lib.rs:27`).
        gvnix_test::nix::unistd::chown(
            &p,
            None,
            Some(gvnix_test::nix::unistd::Gid::from_raw(other_gid)),
        )
        .expect("Failed to chgrp");
    }

    // Force cross-filesystem move using /dev/shm (tmpfs)
    let Some(target_dir) = other_fs() else {
        // gvnix: `tempfile` is not a dependency here (card §11); the second file
        // system comes from `other_fs` above, which is `None` where there is none.
        return;
    };
    let target_path = target_dir.path().join("owned_dir");

    scene
        .ucmd()
        .arg("owned_dir")
        .arg(target_path.to_str().unwrap())
        .succeeds()
        .no_stderr();

    // Check ownership of the directory itself
    let moved_dir_meta = fs::metadata(&target_path).expect("Failed to get dir metadata");
    assert_eq!(
        moved_dir_meta.gid(),
        other_gid,
        "directory gid should be preserved after cross-device move"
    );

    // Check ownership of a file inside the directory
    let file1_meta = fs::metadata(target_path.join("file1")).expect("Failed to get file1 metadata");
    assert_eq!(
        file1_meta.gid(),
        other_gid,
        "file gid should be preserved after cross-device move"
    );

    // Check ownership of a file in a subdirectory
    let file2_meta =
        fs::metadata(target_path.join("sub/file2")).expect("Failed to get file2 metadata");
    assert_eq!(
        file2_meta.gid(),
        other_gid,
        "nested file gid should be preserved after cross-device move"
    );
}
