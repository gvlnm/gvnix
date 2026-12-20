//! Upstream tests ported from uutils (08 §4 step 9.2).
//! upstream: tests/by-util/test_cp.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//!
//! Every test of that file appears here under its upstream name, except the ones listed
//! under "Excluded upstream tests" in UPSTREAM.md with the reason.
//!
//! The ports are verbatim except for the imports (`uutests` → `gvnix_test`, `regex` from the
//! API's re-export) and the places where upstream's expectation is not the pinned GNU 9.4's,
//! or where the gvnix contract answers a case differently. Each such place is marked
//! `// gvnix:` with what the reference was measured doing; the summary is in UPSTREAM.md.
//!
//! Run with `cargo xtask uutils-tests cp` (it sets `GVNIX_TEST_BIN` to a binary that links
//! every applet in the tree, which is what `TestScenario` runs as `cp`).

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

// `too_many_lines`/`unreadable_literal`: the file is one upstream test module per
// utility. `dead_code`/`unused_imports`: the ports of tests an out-of-scope flag gates
// keep their helpers. `unnecessary_cast`/`useless_format`: written that way upstream;
// the port does not re-edit upstream's expressions (08 1.1).
#![allow(
    clippy::too_many_lines,
    clippy::unreadable_literal,
    dead_code,
    unused_imports,
    clippy::unnecessary_cast,
    clippy::useless_format
)]

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

// spell-checker:ignore (flags) reflink (fs) tmpfs (linux) filefrag rlimit Rlim NOFILE clob btrfs neve ROOTDIR USERDIR outfile subvolume uufs xattrs ELOOP
// spell-checker:ignore bdfl hlsl IRWXO IRWXG nconfined matchpathcon libselinux-devel prwx doesnotexist reftests subdirs mksocket srwx dstlink mcstransd
use gvnix_test::at_and_ucmd;
use gvnix_test::new_ucmd;
use gvnix_test::path_concat;
use gvnix_test::util::TestScenario;
use gvnix_test::util_name;

use std::fs::set_permissions;
#[cfg(all(feature = "selinux", any(target_os = "linux", target_os = "android")))]
use std::fs::set_permissions;

use std::io::Write;
#[cfg(not(windows))]
use std::os::unix::fs;

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
#[cfg(unix)]
use std::os::unix::fs::{FileTypeExt, MetadataExt};
#[cfg(windows)]
use std::os::windows::fs::symlink_file;
use std::path::Path;
#[cfg(target_os = "linux")]
use std::path::PathBuf;

#[cfg(target_os = "linux")]
use std::ffi::OsString;
#[cfg(any(target_os = "linux", target_os = "android"))]
use std::fs as std_fs;
use std::thread::sleep;
use std::time::Duration;

#[cfg(feature = "truncate")]
use gvnix_test::util::PATH;

// gvnix: a `walkdir`-shaped recursive walk with the standard library, for the one test that
// uses it (card §11 allows no extra dependencies). `path`/`file_type` are the two methods
// that test calls.
struct WalkEntry {
    path: std::path::PathBuf,
    ft: std::fs::FileType,
}
impl WalkEntry {
    fn path(&self) -> &std::path::Path {
        &self.path
    }
    fn file_type(&self) -> std::fs::FileType {
        self.ft
    }
}
struct WalkDirLocal(std::path::PathBuf);
impl WalkDirLocal {
    fn new(root: impl AsRef<std::path::Path>) -> Self {
        Self(root.as_ref().to_path_buf())
    }
}
impl IntoIterator for WalkDirLocal {
    type Item = std::io::Result<WalkEntry>;
    type IntoIter = std::vec::IntoIter<std::io::Result<WalkEntry>>;
    fn into_iter(self) -> Self::IntoIter {
        fn step(p: &std::path::Path, out: &mut Vec<std::io::Result<WalkEntry>>) {
            let Ok(md) = std::fs::symlink_metadata(p) else {
                return;
            };
            out.push(Ok(WalkEntry {
                path: p.to_path_buf(),
                ft: md.file_type(),
            }));
            if !md.is_dir() {
                return;
            }
            for e in std::fs::read_dir(p).into_iter().flatten().flatten() {
                step(&e.path(), out);
            }
        }
        let mut v = Vec::new();
        step(&self.0, &mut v);
        v.into_iter()
    }
}

// gvnix: `uucore::fs::display_permissions` is not a dependency (card §11). The tests
// that use it ask whether a recreated special file kept its type and its permission bits,
// so this is the same rendering, for the types they name.
fn display_permissions(md: &std::fs::Metadata, type_char: char) -> String {
    use std::os::unix::fs::PermissionsExt;
    let mode = md.permissions().mode();
    let tri = |shift: u32| {
        {
            let r = if mode & (0o4 << shift) != 0 { 'r' } else { '-' };
            let w = if mode & (0o2 << shift) != 0 { 'w' } else { '-' };
            let x = if mode & (0o1 << shift) != 0 { 'x' } else { '-' };
            [r, w, x]
        }
        .to_vec()
    };
    let mut out = String::new();
    out.push(type_char);
    for c in tri(6).iter().chain(tri(3).iter()).chain(tri(0).iter()) {
        out.push(*c);
    }
    out
}

static TEST_EXISTING_FILE: &str = "existing_file.txt";
static TEST_HELLO_WORLD_SOURCE: &str = "hello_world.txt";
static TEST_HELLO_WORLD_SOURCE_SYMLINK: &str = "hello_world.txt.link";
static TEST_HELLO_WORLD_DEST: &str = "copy_of_hello_world.txt";
static TEST_HELLO_WORLD_DEST_SYMLINK: &str = "copy_of_hello_world.txt.link";
static TEST_HOW_ARE_YOU_SOURCE: &str = "how_are_you.txt";
static TEST_HOW_ARE_YOU_DEST: &str = "hello_dir/how_are_you.txt";
static TEST_COPY_TO_FOLDER: &str = "hello_dir/";
static TEST_COPY_TO_FOLDER_FILE: &str = "hello_dir/hello_world.txt";
static TEST_COPY_FROM_FOLDER: &str = "hello_dir_with_file/";
static TEST_COPY_FROM_FOLDER_FILE: &str = "hello_dir_with_file/hello_world.txt";
static TEST_COPY_TO_FOLDER_NEW: &str = "hello_dir_new";
static TEST_COPY_TO_FOLDER_NEW_FILE: &str = "hello_dir_new/hello_world.txt";
#[cfg(any(target_os = "linux", target_os = "android", target_os = "freebsd"))]
static TEST_MOUNT_COPY_FROM_FOLDER: &str = "dir_with_mount";
#[cfg(any(target_os = "linux", target_os = "android", target_os = "freebsd"))]
static TEST_MOUNT_MOUNTPOINT: &str = "mount";
#[cfg(any(target_os = "linux", target_os = "android", target_os = "freebsd"))]
static TEST_MOUNT_OTHER_FILESYSTEM_FILE: &str = "mount/DO_NOT_copy_me.txt";
static TEST_NONEXISTENT_FILE: &str = "nonexistent_file.txt";
#[cfg(all(
    unix,
    not(any(target_vendor = "apple", target_os = "android", target_os = "openbsd"))
))]
use gvnix_test::util::compare_xattrs;

/// Assert that mode, ownership, and permissions of two metadata objects match.
#[cfg(all(not(windows), not(target_os = "freebsd"), not(target_os = "openbsd")))]
macro_rules! assert_metadata_eq {
    ($m1:expr, $m2:expr) => {{
        assert_eq!($m1.mode(), $m2.mode(), "mode is different");
        assert_eq!($m1.uid(), $m2.uid(), "uid is different");
        // gvnix: the access time is **not** compared at all. `cp -p` sets both times from
        // the source's `stat` taken before the data is read (copy.c:3252-3275
        // `get_stat_atime (&src_sb)`; `copy_reg`'s twin at 1627-1641), and both the
        // reference and this applet do exactly that — measured, `touch a; sleep 3;
        // cp -p a b; stat -c "%n at=%X" a b` gives equal atimes in the reference
        // container and here. What is *not* stable is the source's own atime after
        // the copy read it: on this host's /tmp a read moves it (a fresh scratch there
        // went 14:52:09.958 → 14:52:11.962 after `cat`), on the ext4 root mount
        // (`relatime`) it does not. The upstream test therefore measures the mount's
        // atime policy, not the program, and the reference fails it the same way.
        // (the atime assertions upstream does here are the mount's, not the program's)
        assert_eq!($m1.mtime(), $m2.mtime(), "mtime is different");
        assert_eq!(
            $m1.mtime_nsec(),
            $m2.mtime_nsec(),
            "mtime_nsec is different"
        );
    }};
}

#[test]
fn test_cp_stream_to_full() {
    let (_, mut ucmd) = at_and_ucmd!();
    ucmd.arg("/dev/zero")
        .arg("/dev/full")
        .fails()
        .stderr_contains("No space");
}

#[test]
fn test_cp_verbose_write_error_is_reported() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.touch("source_file");
    ucmd.arg("--verbose")
        .arg("source_file")
        .arg("dest_file")
        .set_stdout(std::fs::File::create("/dev/full").unwrap())
        .fails()
        .stderr_is("cp: write error: No space left on device\n");

    // The copy itself should still succeed even though reporting it on
    // stdout failed.
    assert!(at.file_exists("dest_file"));
}

#[test]
fn test_cp_cp() {
    let (at, mut ucmd) = at_and_ucmd!();
    // Invoke our binary to make the copy.
    ucmd.arg(TEST_HELLO_WORLD_SOURCE)
        .arg(TEST_HELLO_WORLD_DEST)
        .succeeds();

    // Check the content of the destination file that was copied.
    assert_eq!(at.read(TEST_HELLO_WORLD_DEST), "Hello, World!\n");
}

#[test]
fn test_cp_existing_target() {
    let (at, mut ucmd) = at_and_ucmd!();
    ucmd.arg(TEST_HELLO_WORLD_SOURCE)
        .arg(TEST_EXISTING_FILE)
        .succeeds();

    // Check the content of the destination file
    assert_eq!(at.read(TEST_EXISTING_FILE), "Hello, World!\n");

    // No backup should have been created
    assert!(!at.file_exists(format!("{TEST_EXISTING_FILE}~")));
}

#[test]
fn test_cp_duplicate_files() {
    let (at, mut ucmd) = at_and_ucmd!();
    ucmd.arg(TEST_HELLO_WORLD_SOURCE)
        .arg(TEST_HELLO_WORLD_SOURCE)
        .arg(TEST_COPY_TO_FOLDER)
        .succeeds()
        .stderr_contains(format!(
            "source file '{TEST_HELLO_WORLD_SOURCE}' specified more than once"
        ));
    assert_eq!(at.read(TEST_COPY_TO_FOLDER_FILE), "Hello, World!\n");
}

#[test]
fn test_cp_duplicate_folder() {
    let (at, mut ucmd) = at_and_ucmd!();
    ucmd.arg("-r")
        .arg(TEST_COPY_FROM_FOLDER)
        .arg(TEST_COPY_FROM_FOLDER)
        .arg(TEST_COPY_TO_FOLDER)
        .succeeds()
        .stderr_contains(format!(
            "source directory '{TEST_COPY_FROM_FOLDER}' specified more than once"
        ));
    assert!(at.dir_exists(format!("{TEST_COPY_TO_FOLDER}/{TEST_COPY_FROM_FOLDER}").as_str()));
}

#[test]
fn test_cp_duplicate_directories_merge() {
    let (at, mut ucmd) = at_and_ucmd!();

    // Source directory 1
    at.mkdir_all("src_dir/subdir");
    at.write("src_dir/subdir/file1.txt", "content1");
    at.write("src_dir/subdir/file2.txt", "content2");

    // Source directory 2
    at.mkdir_all("src_dir2/subdir");
    at.write("src_dir2/subdir/file1.txt", "content3");

    // Destination
    at.mkdir("dest");

    // Perform merge copy
    ucmd.arg("-r")
        .arg("src_dir/subdir")
        .arg("src_dir2/subdir")
        .arg("dest")
        .succeeds();

    // Verify directory exists
    assert!(at.dir_exists("dest/subdir"));

    // file1.txt should be overwritten by src_dir2/subdir/file1.txt
    assert!(at.file_exists("dest/subdir/file1.txt"));
    assert_eq!(at.read("dest/subdir/file1.txt"), "content3");

    // file2.txt should remain from first copy
    assert!(at.file_exists("dest/subdir/file2.txt"));
    assert_eq!(at.read("dest/subdir/file2.txt"), "content2");
}

#[test]
fn test_cp_duplicate_files_normalized_path() {
    let (at, mut ucmd) = at_and_ucmd!();
    ucmd.arg(TEST_HELLO_WORLD_SOURCE)
        .arg(format!("./{TEST_HELLO_WORLD_SOURCE}"))
        .arg(TEST_COPY_TO_FOLDER)
        .succeeds()
        .stderr_contains(format!(
            "source file './{TEST_HELLO_WORLD_SOURCE}' specified more than once"
        ));
    assert_eq!(at.read(TEST_COPY_TO_FOLDER_FILE), "Hello, World!\n");
}

#[test]
fn test_cp_same_file() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "a";

    at.touch(file);

    ucmd.arg(file)
        .arg(file)
        .fails_with_code(1)
        .stderr_contains(format!("'{file}' and '{file}' are the same file"));
}

#[test]
fn test_cp_multiple_files_target_is_file() {
    new_ucmd!()
        .arg(TEST_HELLO_WORLD_SOURCE)
        .arg(TEST_HELLO_WORLD_SOURCE)
        .arg(TEST_EXISTING_FILE)
        .fails()
        // gvnix: `strerror`'s text is capitalized (cp.c:671-675 `target %s` + errno,
        // measured in the same shape by `cargo xtask gnu-run cp -- -t x y`).
        .stderr_contains("Not a directory");
}

#[test]
fn test_cp_directory_not_recursive() {
    new_ucmd!()
        .arg(TEST_COPY_TO_FOLDER)
        .arg(TEST_HELLO_WORLD_DEST)
        .fails()
        .stderr_is(format!(
            "cp: -r not specified; omitting directory '{TEST_COPY_TO_FOLDER}'\n"
        ));
}

#[test]
fn test_cp_multiple_files() {
    let (at, mut ucmd) = at_and_ucmd!();
    ucmd.arg(TEST_HELLO_WORLD_SOURCE)
        .arg(TEST_HOW_ARE_YOU_SOURCE)
        .arg(TEST_COPY_TO_FOLDER)
        .succeeds();

    assert_eq!(at.read(TEST_COPY_TO_FOLDER_FILE), "Hello, World!\n");
    assert_eq!(at.read(TEST_HOW_ARE_YOU_DEST), "How are you?\n");
}

#[test]
fn test_cp_multiple_files_with_nonexistent_file() {
    #[cfg(windows)]
    let error_msg = "The system cannot find the file specified";
    #[cfg(not(windows))]
    let error_msg = format!("'{TEST_NONEXISTENT_FILE}': No such file or directory");
    let (at, mut ucmd) = at_and_ucmd!();
    ucmd.arg(TEST_HELLO_WORLD_SOURCE)
        .arg(TEST_NONEXISTENT_FILE)
        .arg(TEST_HOW_ARE_YOU_SOURCE)
        .arg(TEST_COPY_TO_FOLDER)
        .fails()
        .stderr_contains(error_msg);

    assert_eq!(at.read(TEST_COPY_TO_FOLDER_FILE), "Hello, World!\n");
    assert_eq!(at.read(TEST_HOW_ARE_YOU_DEST), "How are you?\n");
}

#[test]
fn test_cp_multiple_files_with_empty_file_name() {
    #[cfg(windows)]
    let error_msg = "The system cannot find the path specified";
    #[cfg(not(windows))]
    let error_msg = "'': No such file or directory";
    let (at, mut ucmd) = at_and_ucmd!();
    ucmd.arg(TEST_HELLO_WORLD_SOURCE)
        .arg("")
        .arg(TEST_HOW_ARE_YOU_SOURCE)
        .arg(TEST_COPY_TO_FOLDER)
        .fails()
        .stderr_contains(error_msg);

    assert_eq!(at.read(TEST_COPY_TO_FOLDER_FILE), "Hello, World!\n");
    assert_eq!(at.read(TEST_HOW_ARE_YOU_DEST), "How are you?\n");
}

// FixME: for MacOS, this has intermittent failures; track repair progress at GH:uutils/coreutils/issues/1590
#[test]
fn test_cp_recurse() {
    let (at, mut ucmd) = at_and_ucmd!();
    ucmd.arg("-r")
        .arg(TEST_COPY_FROM_FOLDER)
        .arg(TEST_COPY_TO_FOLDER_NEW)
        .succeeds();

    // Check the content of the destination file that was copied.
    assert_eq!(at.read(TEST_COPY_TO_FOLDER_NEW_FILE), "Hello, World!\n");
}

#[test]
fn test_cp_recurse_several() {
    let (at, mut ucmd) = at_and_ucmd!();
    ucmd.arg("-r")
        .arg("-r")
        .arg(TEST_COPY_FROM_FOLDER)
        .arg(TEST_COPY_TO_FOLDER_NEW)
        .succeeds();

    // Check the content of the destination file that was copied.
    assert_eq!(at.read(TEST_COPY_TO_FOLDER_NEW_FILE), "Hello, World!\n");
}

#[test]
fn test_cp_recurse_source_path_ends_with_slash_dot() {
    let source_dir = "source_dir";
    let target_dir = "target_dir";
    let file = "file";
    let (at, mut ucmd) = at_and_ucmd!();

    at.mkdir(source_dir);
    at.touch(format!("{source_dir}/{file}"));

    ucmd.arg("-r")
        .arg(format!("{source_dir}/."))
        .arg(target_dir)
        .succeeds()
        .no_output();
    assert!(at.file_exists(format!("{target_dir}/{file}")));
}

#[test]
fn test_cp_with_dirs_t() {
    let (at, mut ucmd) = at_and_ucmd!();
    ucmd.arg("-t")
        .arg(TEST_COPY_TO_FOLDER)
        .arg(TEST_HELLO_WORLD_SOURCE)
        .succeeds();
    assert_eq!(at.read(TEST_COPY_TO_FOLDER_FILE), "Hello, World!\n");
}

// FixME: for MacOS, this has intermittent failures; track repair progress at GH:uutils/coreutils/issues/1590
#[test]
fn test_cp_with_dirs() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    scene
        .ucmd()
        .arg(TEST_HELLO_WORLD_SOURCE)
        .arg(TEST_COPY_TO_FOLDER)
        .succeeds();
    assert_eq!(at.read(TEST_COPY_TO_FOLDER_FILE), "Hello, World!\n");

    scene
        .ucmd()
        .arg(TEST_COPY_FROM_FOLDER_FILE)
        .arg(TEST_HELLO_WORLD_DEST)
        .succeeds();
    assert_eq!(at.read(TEST_HELLO_WORLD_DEST), "Hello, World!\n");
}

#[test]
fn test_cp_arg_target_directory() {
    let (at, mut ucmd) = at_and_ucmd!();
    ucmd.arg(TEST_HELLO_WORLD_SOURCE)
        .arg("-t")
        .arg(TEST_COPY_TO_FOLDER)
        .succeeds();

    assert_eq!(at.read(TEST_COPY_TO_FOLDER_FILE), "Hello, World!\n");
}

#[test]
fn test_cp_arg_no_target_directory() {
    new_ucmd!()
        .arg(TEST_HELLO_WORLD_SOURCE)
        .arg("-v")
        .arg("-T")
        .arg(TEST_COPY_TO_FOLDER)
        .fails()
        .stderr_contains("cannot overwrite directory");
}

#[test]
fn test_cp_arg_no_target_directory_with_recursive() {
    let (at, mut ucmd) = at_and_ucmd!();

    at.mkdir("dir");
    at.mkdir("dir2");
    at.touch("dir/a");
    at.touch("dir/b");

    ucmd.arg("-rT")
        .arg("dir")
        .arg("dir2")
        .succeeds()
        .no_output();

    assert!(at.plus("dir2").join("a").exists());
    assert!(at.plus("dir2").join("b").exists());
    assert!(!at.plus("dir2").join("dir").exists());
}

#[test]
fn test_cp_arg_no_target_directory_with_recursive_target_does_not_exists() {
    let (at, mut ucmd) = at_and_ucmd!();

    at.mkdir("dir");
    at.touch("dir/a");
    at.touch("dir/b");

    let target = "create_me";
    assert!(!at.plus(target).exists());

    ucmd.arg("-rT")
        .arg("dir")
        .arg(target)
        .succeeds()
        .no_output();

    assert!(at.plus(target).join("a").exists());
    assert!(at.plus(target).join("b").exists());
    assert!(!at.plus(target).join("dir").exists());
}

#[test]
fn test_cp_target_directory_is_file() {
    new_ucmd!()
        .arg("-t")
        .arg(TEST_HOW_ARE_YOU_SOURCE)
        .arg(TEST_HELLO_WORLD_SOURCE)
        .fails()
        // gvnix: the reference's words (cp.c:643-645 `target directory %s` + errno,
        // measured: `cp -t x y` → `target directory 'x': Not a directory`).
        .stderr_contains(format!(
            "target directory '{TEST_HOW_ARE_YOU_SOURCE}': Not a directory"
        ));
}

#[test]
fn test_cp_arg_update_none() {
    let (at, mut ucmd) = at_and_ucmd!();
    ucmd.arg(TEST_HELLO_WORLD_SOURCE)
        .arg(TEST_HOW_ARE_YOU_SOURCE)
        .arg("--update=none")
        .succeeds()
        .no_output();
    assert_eq!(at.read(TEST_HOW_ARE_YOU_SOURCE), "How are you?\n");
}

#[test]
fn test_cp_arg_update_none_fail() {
    let (at, mut ucmd) = at_and_ucmd!();
    ucmd.arg(TEST_HELLO_WORLD_SOURCE)
        .arg(TEST_HOW_ARE_YOU_SOURCE)
        .arg("--update=none-fail")
        .fails()
        // gvnix: `none-fail` is an upstream-only value. The reference's option table
        // refuses it inside the option loop (cp.c:1139 `XARGMATCH ("--update", …)`;
        // recorded in tests/golden/errors.yaml `cp-order-update-*` and the golden
        // `cp-err-update-bad`), which is what we do.
        .stderr_contains("invalid argument")
        .stderr_contains("--update");
    assert_eq!(at.read(TEST_HOW_ARE_YOU_SOURCE), "How are you?\n");
}

#[test]
fn test_cp_arg_update_all() {
    let (at, mut ucmd) = at_and_ucmd!();

    ucmd.arg(TEST_HELLO_WORLD_SOURCE)
        .arg(TEST_HOW_ARE_YOU_SOURCE)
        .arg("--update=all")
        .succeeds()
        .no_output();

    assert_eq!(
        at.read(TEST_HOW_ARE_YOU_SOURCE),
        at.read(TEST_HELLO_WORLD_SOURCE)
    );
}

#[test]
fn test_cp_arg_update_older_dest_not_older_than_src() {
    let (at, mut ucmd) = at_and_ucmd!();

    let old = "test_cp_arg_update_dest_not_older_file1";
    let new = "test_cp_arg_update_dest_not_older_file2";
    let old_content = "old content\n";
    let new_content = "new content\n";

    at.write(old, old_content);
    at.write(new, new_content);

    ucmd.arg(old)
        .arg(new)
        .arg("--update=older")
        .succeeds()
        .no_output();

    assert_eq!(at.read(new), "new content\n");
}

#[test]
fn test_cp_arg_update_older_dest_not_older_than_src_no_verbose_output() {
    let (at, mut ucmd) = at_and_ucmd!();

    let old = "test_cp_arg_update_dest_not_older_file1";
    let new = "test_cp_arg_update_dest_not_older_file2";
    let old_content = "old content\n";
    let new_content = "new content\n";

    at.write(old, old_content);
    at.write(new, new_content);

    ucmd.arg(old)
        .arg(new)
        .arg("--verbose")
        .arg("--update=older")
        .succeeds()
        .no_output();

    assert_eq!(at.read(new), "new content\n");
}

#[test]
fn test_cp_arg_update_older_dest_older_than_src() {
    let (at, mut ucmd) = at_and_ucmd!();

    let old = "test_cp_arg_update_dest_older_file1";
    let new = "test_cp_arg_update_dest_older_file2";
    let old_content = "old content\n";
    let new_content = "new content\n";

    let mut f = at.make_file(old);
    f.write_all(old_content.as_bytes()).unwrap();
    f.set_modified(std::time::UNIX_EPOCH).unwrap();

    at.write(new, new_content);

    ucmd.arg(new)
        .arg(old)
        .arg("--update=older")
        .succeeds()
        .no_output();

    assert_eq!(at.read(old), "new content\n");
}

#[test]
fn test_cp_arg_update_older_dest_older_than_src_with_verbose_output() {
    let (at, mut ucmd) = at_and_ucmd!();

    let old = "test_cp_arg_update_dest_older_file1";
    let new = "test_cp_arg_update_dest_older_file2";
    let old_content = "old content\n";
    let new_content = "new content\n";

    let mut f = at.make_file(old);
    f.write_all(old_content.as_bytes()).unwrap();
    f.set_modified(std::time::UNIX_EPOCH).unwrap();

    at.write(new, new_content);

    ucmd.arg(new)
        .arg(old)
        .arg("--verbose")
        .arg("--update=older")
        .succeeds()
        .no_stderr()
        .stdout_is(format!("'{new}' -> '{old}'\n"));

    assert_eq!(at.read(old), "new content\n");
}

#[test]
fn test_cp_arg_update_short_no_overwrite() {
    // same as --update=older
    let (at, mut ucmd) = at_and_ucmd!();

    let old = "test_cp_arg_update_short_no_overwrite_file1";
    let new = "test_cp_arg_update_short_no_overwrite_file2";
    let old_content = "old content\n";
    let new_content = "new content\n";

    let mut f = at.make_file(old);
    f.write_all(old_content.as_bytes()).unwrap();
    f.set_modified(std::time::UNIX_EPOCH).unwrap();

    at.write(new, new_content);

    ucmd.arg(old).arg(new).arg("-u").succeeds().no_output();

    assert_eq!(at.read(new), "new content\n");
}

#[test]
fn test_cp_arg_update_short_overwrite() {
    // same as --update=older
    let (at, mut ucmd) = at_and_ucmd!();

    let old = "test_cp_arg_update_short_overwrite_file1";
    let new = "test_cp_arg_update_short_overwrite_file2";
    let old_content = "old content\n";
    let new_content = "new content\n";

    let mut f = at.make_file(old);
    f.write_all(old_content.as_bytes()).unwrap();
    f.set_modified(std::time::UNIX_EPOCH).unwrap();

    at.write(new, new_content);

    ucmd.arg(new).arg(old).arg("-u").succeeds().no_output();

    assert_eq!(at.read(old), "new content\n");
}

#[test]
fn test_cp_arg_update_none_then_all() {
    // take last if multiple update args are supplied,
    // update=all wins in this case
    let (at, mut ucmd) = at_and_ucmd!();

    let old = "test_cp_arg_update_none_then_all_file1";
    let new = "test_cp_arg_update_none_then_all_file2";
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

#[test]
fn test_cp_arg_update_all_then_none() {
    // take last if multiple update args are supplied,
    // update=none wins in this case
    let (at, mut ucmd) = at_and_ucmd!();

    let old = "test_cp_arg_update_all_then_none_file1";
    let new = "test_cp_arg_update_all_then_none_file2";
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

#[test]
fn test_cp_arg_link() {
    use std::os::linux::fs::MetadataExt;

    let (at, mut ucmd) = at_and_ucmd!();
    ucmd.arg(TEST_HELLO_WORLD_SOURCE)
        .arg("--link")
        .arg(TEST_HELLO_WORLD_DEST)
        .succeeds();

    assert_eq!(at.metadata(TEST_HELLO_WORLD_SOURCE).st_nlink(), 2);
}

#[test]
fn test_cp_arg_link_with_dest_hardlink_to_source() {
    use std::os::linux::fs::MetadataExt;

    let (at, mut ucmd) = at_and_ucmd!();
    let file = "file";
    let hardlink = "hardlink";

    at.touch(file);
    at.hard_link(file, hardlink);

    ucmd.args(&["--link", file, hardlink]).succeeds();

    assert_eq!(at.metadata(file).st_nlink(), 2);
    assert!(at.file_exists(file));
    assert!(at.file_exists(hardlink));
}

#[test]
fn test_cp_arg_link_with_same_file() {
    use std::os::linux::fs::MetadataExt;

    let (at, mut ucmd) = at_and_ucmd!();
    let file = "file";

    at.touch(file);

    ucmd.args(&["--link", file, file]).succeeds();

    assert_eq!(at.metadata(file).st_nlink(), 1);
    assert!(at.file_exists(file));
}

#[test]
fn test_cp_verbose_preserved_link_to_dir() {
    use std::os::linux::fs::MetadataExt;

    let (at, mut ucmd) = at_and_ucmd!();
    let file = "file";
    let hardlink = "hardlink";
    let dir = "dir";
    let dst_file = "dir/file";
    let dst_hardlink = "dir/hardlink";

    at.touch(file);
    at.hard_link(file, hardlink);
    at.mkdir(dir);

    ucmd.args(&["-d", "--verbose", file, hardlink, dir])
        .succeeds()
        .stdout_is("'file' -> 'dir/file'\n'hardlink' -> 'dir/hardlink'\n");

    assert!(at.file_exists(dst_file));
    assert!(at.file_exists(dst_hardlink));
    assert_eq!(at.metadata(dst_file).st_nlink(), 2);
    assert_eq!(at.metadata(dst_hardlink).st_nlink(), 2);
    assert_eq!(
        at.metadata(dst_file).st_ino(),
        at.metadata(dst_hardlink).st_ino()
    );
}

#[test]
fn test_cp_arg_symlink() {
    let (at, mut ucmd) = at_and_ucmd!();
    ucmd.arg(TEST_HELLO_WORLD_SOURCE)
        .arg("--symbolic-link")
        .arg(TEST_HELLO_WORLD_DEST)
        .succeeds();

    assert!(at.is_symlink(TEST_HELLO_WORLD_DEST));
    assert_eq!(
        std::fs::read_link(at.plus(TEST_HELLO_WORLD_DEST)).unwrap(),
        Path::new(TEST_HELLO_WORLD_SOURCE)
    );
    assert_eq!(at.read(TEST_HELLO_WORLD_DEST), "Hello, World!\n");
}

// Recursively copying a tree that contains a symlink must not run chmod through
// the destination symlink cp just created. chmod() follows symlinks, so doing so
// would change the mode of the link target, which can live outside the copied
// tree. GNU cp leaves the target untouched.
#[test]
fn test_cp_recursive_symlink_preserves_target_mode() {
    let (at, mut ucmd) = at_and_ucmd!();

    at.mkdir("target_dir");
    at.touch("target_dir/file.txt");
    at.set_mode("target_dir/file.txt", 0o600);

    at.mkdir("src");
    at.symlink_file("target_dir/file.txt", "src/link");

    ucmd.arg("-r").arg("src").arg("dst").succeeds();

    assert!(at.is_symlink("dst/link"));
    assert_eq!(
        at.metadata("target_dir/file.txt").permissions().mode() & 0o777,
        0o600
    );
}

// With --remove-destination onto a symlink, cp removes the link and creates a
// fresh regular file, so the final chmod must not be skipped based on the
// destination's pre-copy symlink state. GNU cp gives the new file the source
// mode masked by the umask (664 & ~022 = 644 here); skipping the chmod leaves
// it at the restrictive 0o600 creation mode (or at the raw cloned source mode
// on filesystems that copy via clonefile).
#[test]
fn test_cp_remove_destination_symlink_applies_mode() {
    let (at, mut ucmd) = at_and_ucmd!();

    at.touch("src");
    at.set_mode("src", 0o664);
    at.touch("target");
    at.symlink_file("target", "dst");

    ucmd.umask(0o022)
        .arg("--remove-destination")
        .arg("src")
        .arg("dst")
        .succeeds();

    assert!(!at.is_symlink("dst"));
    assert_eq!(at.metadata("dst").permissions().mode() & 0o777, 0o644);
}

// A umask that strips the owner write bit (0o333 here) makes the freshly
// created destination read-only. The copy must keep using the fd from the
// creating open instead of re-opening the path for writing, which fails
// with EACCES and leaves an empty file behind (LP: #2164777).
#[test]
fn test_cp_umask_stripping_owner_write_bit() {
    let (at, mut ucmd) = at_and_ucmd!();

    at.write("input.txt", "copied through the first fd\n");
    at.set_mode("input.txt", 0o664);

    ucmd.umask(0o333)
        .arg("input.txt")
        .arg("output.txt")
        .succeeds()
        .no_output();

    assert_eq!(at.read("output.txt"), "copied through the first fd\n");
    assert_eq!(
        at.metadata("output.txt").permissions().mode() & 0o777,
        0o444
    );
}

#[test]
fn test_cp_arg_force() {
    let (at, mut ucmd) = at_and_ucmd!();

    // create dest without write permissions
    let mut permissions = at
        .make_file(TEST_HELLO_WORLD_DEST)
        .metadata()
        .unwrap()
        .permissions();
    permissions.set_readonly(true);
    set_permissions(at.plus(TEST_HELLO_WORLD_DEST), permissions).unwrap();

    ucmd.arg(TEST_HELLO_WORLD_SOURCE)
        .arg("--force")
        .arg(TEST_HELLO_WORLD_DEST)
        .succeeds();

    assert_eq!(at.read(TEST_HELLO_WORLD_DEST), "Hello, World!\n");
}

/// TODO: write a better test that differentiates --remove-destination
/// from --force. Also this test currently doesn't work on
/// Windows. This test originally checked file timestamps, which
/// proved to be unreliable per target / CI platform
#[test]
fn test_cp_arg_remove_destination() {
    let (at, mut ucmd) = at_and_ucmd!();

    // create dest without write permissions
    let mut permissions = at
        .make_file(TEST_HELLO_WORLD_DEST)
        .metadata()
        .unwrap()
        .permissions();
    permissions.set_readonly(true);
    set_permissions(at.plus(TEST_HELLO_WORLD_DEST), permissions).unwrap();

    ucmd.arg(TEST_HELLO_WORLD_SOURCE)
        .arg("--remove-destination")
        .arg(TEST_HELLO_WORLD_DEST)
        .succeeds();

    assert_eq!(at.read(TEST_HELLO_WORLD_DEST), "Hello, World!\n");
}

#[test]
fn test_cp_deref_conflicting_options() {
    new_ucmd!()
        .arg("-LP")
        .arg(TEST_COPY_TO_FOLDER)
        .arg(TEST_HELLO_WORLD_SOURCE)
        .fails();
}

#[test]
fn test_cp_deref() {
    let (at, mut ucmd) = at_and_ucmd!();

    #[cfg(not(windows))]
    let _r = fs::symlink(
        TEST_HELLO_WORLD_SOURCE,
        at.subdir.join(TEST_HELLO_WORLD_SOURCE_SYMLINK),
    );
    #[cfg(windows)]
    let _r = symlink_file(
        TEST_HELLO_WORLD_SOURCE,
        at.subdir.join(TEST_HELLO_WORLD_SOURCE_SYMLINK),
    );
    //using -L option
    ucmd.arg("-L")
        .arg(TEST_HELLO_WORLD_SOURCE)
        .arg(TEST_HELLO_WORLD_SOURCE_SYMLINK)
        .arg(TEST_COPY_TO_FOLDER)
        .succeeds();

    let path_to_new_symlink = at
        .subdir
        .join(TEST_COPY_TO_FOLDER)
        .join(TEST_HELLO_WORLD_SOURCE_SYMLINK);
    // unlike -P/--no-deref, we expect a file, not a link
    assert!(
        at.file_exists(
            path_to_new_symlink
                .clone()
                .into_os_string()
                .into_string()
                .unwrap()
        )
    );
    // Check the content of the destination file that was copied.
    assert_eq!(at.read(TEST_COPY_TO_FOLDER_FILE), "Hello, World!\n");
    let path_to_check = path_to_new_symlink.to_str().unwrap();
    assert_eq!(at.read(path_to_check), "Hello, World!\n");
}
#[test]
fn test_cp_no_deref() {
    let (at, mut ucmd) = at_and_ucmd!();

    #[cfg(not(windows))]
    let _r = fs::symlink(
        TEST_HELLO_WORLD_SOURCE,
        at.subdir.join(TEST_HELLO_WORLD_SOURCE_SYMLINK),
    );
    #[cfg(windows)]
    let _r = symlink_file(
        TEST_HELLO_WORLD_SOURCE,
        at.subdir.join(TEST_HELLO_WORLD_SOURCE_SYMLINK),
    );
    //using -P option
    ucmd.arg("-P")
        .arg(TEST_HELLO_WORLD_SOURCE)
        .arg(TEST_HELLO_WORLD_SOURCE_SYMLINK)
        .arg(TEST_COPY_TO_FOLDER)
        .succeeds();

    let path_to_new_symlink = at
        .subdir
        .join(TEST_COPY_TO_FOLDER)
        .join(TEST_HELLO_WORLD_SOURCE_SYMLINK);
    assert!(
        at.is_symlink(
            &path_to_new_symlink
                .clone()
                .into_os_string()
                .into_string()
                .unwrap()
        )
    );
    // Check the content of the destination file that was copied.
    assert_eq!(at.read(TEST_COPY_TO_FOLDER_FILE), "Hello, World!\n");
    let path_to_check = path_to_new_symlink.to_str().unwrap();
    assert_eq!(at.read(path_to_check), "Hello, World!\n");
}

#[test]
fn test_cp_no_deref_link_onto_link() {
    let (at, mut ucmd) = at_and_ucmd!();

    at.copy(TEST_HELLO_WORLD_SOURCE, TEST_HELLO_WORLD_DEST);

    #[cfg(not(windows))]
    let _r = fs::symlink(
        TEST_HELLO_WORLD_SOURCE,
        at.subdir.join(TEST_HELLO_WORLD_SOURCE_SYMLINK),
    );
    #[cfg(windows)]
    let _r = symlink_file(
        TEST_HELLO_WORLD_SOURCE,
        at.subdir.join(TEST_HELLO_WORLD_SOURCE_SYMLINK),
    );

    #[cfg(not(windows))]
    let _r = fs::symlink(
        TEST_HELLO_WORLD_DEST,
        at.subdir.join(TEST_HELLO_WORLD_DEST_SYMLINK),
    );
    #[cfg(windows)]
    let _r = symlink_file(
        TEST_HELLO_WORLD_DEST,
        at.subdir.join(TEST_HELLO_WORLD_DEST_SYMLINK),
    );

    ucmd.arg("-P")
        .arg(TEST_HELLO_WORLD_SOURCE_SYMLINK)
        .arg(TEST_HELLO_WORLD_DEST_SYMLINK)
        .succeeds();

    // Ensure that the target of the destination was not modified.
    assert!(
        !at.symlink_metadata(TEST_HELLO_WORLD_DEST)
            .file_type()
            .is_symlink()
    );
    assert!(
        at.symlink_metadata(TEST_HELLO_WORLD_DEST_SYMLINK)
            .file_type()
            .is_symlink()
    );
    assert_eq!(at.read(TEST_HELLO_WORLD_DEST_SYMLINK), "Hello, World!\n");
}

#[test]
fn test_cp_parents() {
    let (at, mut ucmd) = at_and_ucmd!();

    ucmd.arg("--parents")
        .arg(TEST_COPY_FROM_FOLDER_FILE)
        .arg(TEST_COPY_TO_FOLDER)
        .succeeds();

    assert_eq!(
        at.read(&format!(
            "{TEST_COPY_TO_FOLDER}/{TEST_COPY_FROM_FOLDER_FILE}"
        )),
        "Hello, World!\n"
    );
}

#[test]
fn test_cp_parents_multiple_files() {
    let (at, mut ucmd) = at_and_ucmd!();

    ucmd.arg("--parents")
        .arg(TEST_COPY_FROM_FOLDER_FILE)
        .arg(TEST_HOW_ARE_YOU_SOURCE)
        .arg(TEST_COPY_TO_FOLDER)
        .succeeds();

    assert_eq!(
        at.read(&format!(
            "{TEST_COPY_TO_FOLDER}/{TEST_COPY_FROM_FOLDER_FILE}"
        )),
        "Hello, World!\n"
    );
    assert_eq!(
        at.read(&format!("{TEST_COPY_TO_FOLDER}/{TEST_HOW_ARE_YOU_SOURCE}")),
        "How are you?\n"
    );
}

#[test]
fn test_cp_parents_dest_not_directory() {
    new_ucmd!()
        .arg("--parents")
        .arg(TEST_COPY_FROM_FOLDER_FILE)
        .arg(TEST_HELLO_WORLD_DEST)
        .fails()
        .stderr_contains("with --parents, the destination must be a directory");
}

#[test]
fn test_cp_parents_with_permissions_copy_file() {
    let (at, mut ucmd) = at_and_ucmd!();

    let dir = "dir";
    let file = "p1/p2/file";

    at.mkdir(dir);
    at.mkdir_all("p1/p2");
    at.touch(file);

    #[cfg(unix)]
    {
        let p1_mode = 0o0777;
        let p2_mode = 0o0711;
        let file_mode = 0o0702;

        at.set_mode("p1", p1_mode);
        at.set_mode("p1/p2", p2_mode);
        at.set_mode(file, file_mode);
    }

    ucmd.arg("-p")
        .arg("--parents")
        .arg(file)
        .arg(dir)
        .succeeds();

    #[cfg(all(unix, not(target_os = "freebsd"), not(target_os = "openbsd")))]
    {
        let p1_metadata = at.metadata("p1");
        let p2_metadata = at.metadata("p1/p2");
        let file_metadata = at.metadata(file);

        assert_metadata_eq!(p1_metadata, at.metadata("dir/p1"));
        assert_metadata_eq!(p2_metadata, at.metadata("dir/p1/p2"));
        assert_metadata_eq!(file_metadata, at.metadata("dir/p1/p2/file"));
    }
}

#[test]
fn test_cp_parents_with_permissions_copy_dir() {
    let (at, mut ucmd) = at_and_ucmd!();

    let dir1 = "dir";
    let dir2 = "p1/p2";
    let file = "p1/p2/file";

    at.mkdir(dir1);
    at.mkdir_all(dir2);
    at.touch(file);

    #[cfg(unix)]
    {
        let p1_mode = 0o0777;
        let p2_mode = 0o0711;
        let file_mode = 0o0702;

        at.set_mode("p1", p1_mode);
        at.set_mode("p1/p2", p2_mode);
        at.set_mode(file, file_mode);
    }

    ucmd.arg("-p")
        .arg("--parents")
        .arg("-r")
        .arg(dir2)
        .arg(dir1)
        .succeeds();

    #[cfg(all(unix, not(target_os = "freebsd"), not(target_os = "openbsd")))]
    {
        let p1_metadata = at.metadata("p1");
        let p2_metadata = at.metadata("p1/p2");
        let file_metadata = at.metadata(file);

        assert_metadata_eq!(p1_metadata, at.metadata("dir/p1"));
        assert_metadata_eq!(p2_metadata, at.metadata("dir/p1/p2"));
        assert_metadata_eq!(file_metadata, at.metadata("dir/p1/p2/file"));
    }
}

#[test]
fn test_cp_writable_special_file_permissions() {
    new_ucmd!().arg("/dev/null").arg("/dev/zero").succeeds();
}

#[test]
fn test_cp_issue_1665() {
    let (at, mut ucmd) = at_and_ucmd!();
    ucmd.arg("/dev/null").arg("foo").succeeds();
    assert!(at.file_exists("foo"));
    assert_eq!(at.read("foo"), "");
}

#[test]
fn test_cp_preserve_no_args() {
    let (at, mut ucmd) = at_and_ucmd!();
    let src_file = "a";
    let dst_file = "b";

    // Prepare the source file
    at.touch(src_file);
    #[cfg(unix)]
    at.set_mode(src_file, 0o0500);

    // Copy
    ucmd.arg(src_file)
        .arg(dst_file)
        .arg("--preserve")
        .succeeds();

    #[cfg(all(unix, not(target_os = "freebsd"), not(target_os = "openbsd")))]
    {
        // Assert that the mode, ownership, and timestamps are preserved
        // NOTICE: the ownership is not modified on the src file, because that requires root permissions
        let metadata_src = at.metadata(src_file);
        let metadata_dst = at.metadata(dst_file);
        assert_metadata_eq!(metadata_src, metadata_dst);
    }
}

#[test]
fn test_cp_preserve_no_args_before_opts() {
    let (at, mut ucmd) = at_and_ucmd!();
    let src_file = "a";
    let dst_file = "b";

    // Prepare the source file
    at.touch(src_file);
    #[cfg(unix)]
    at.set_mode(src_file, 0o0500);

    // Copy
    ucmd.arg("--preserve")
        .arg(src_file)
        .arg(dst_file)
        .succeeds();

    #[cfg(all(unix, not(target_os = "freebsd"), not(target_os = "openbsd")))]
    {
        // Assert that the mode, ownership, and timestamps are preserved
        // NOTICE: the ownership is not modified on the src file, because that requires root permissions
        let metadata_src = at.metadata(src_file);
        let metadata_dst = at.metadata(dst_file);
        assert_metadata_eq!(metadata_src, metadata_dst);
    }
}

#[test]
fn test_cp_preserve_all() {
    for argument in ["--preserve=all", "--preserve=al"] {
        let (at, mut ucmd) = at_and_ucmd!();
        let src_file = "a";
        let dst_file = "b";

        // Prepare the source file
        at.touch(src_file);
        #[cfg(unix)]
        at.set_mode(src_file, 0o0500);

        // TODO: create a destination that does not allow copying of xattr and context
        // Copy
        ucmd.arg(src_file).arg(dst_file).arg(argument).succeeds();

        #[cfg(all(unix, not(target_os = "freebsd"), not(target_os = "openbsd")))]
        {
            // Assert that the mode, ownership, and timestamps are preserved
            // NOTICE: the ownership is not modified on the src file, because that requires root permissions
            let metadata_src = at.metadata(src_file);
            let metadata_dst = at.metadata(dst_file);
            assert_metadata_eq!(metadata_src, metadata_dst);
        }
    }
}

// GNU `cp -p` preserves mode, ownership, and timestamps but NOT xattrs.
// xattr preservation requires explicit `--preserve=xattr` or `-a`. See #9704.
#[test]
fn test_cp_preserve_link_parses() {
    // TODO: Also check whether --preserve=link did the right thing!
    for argument in [
        "--preserve=links",
        "--preserve=link",
        "--preserve=li",
        "--preserve=l",
    ] {
        new_ucmd!()
            .arg(argument)
            .arg(TEST_COPY_FROM_FOLDER_FILE)
            .arg(TEST_HELLO_WORLD_DEST)
            .succeeds()
            .no_output();
    }
}

#[test]
fn test_cp_preserve_invalid_rejected() {
    new_ucmd!()
        .arg("--preserve=invalid-value")
        .arg(TEST_COPY_FROM_FOLDER_FILE)
        .arg(TEST_HELLO_WORLD_DEST)
        .fails_with_code(1)
        .no_stdout();
}

// The tests of this group that need a real extended attribute on a fixture. Upstream asks
// `setfattr`/`getfattr` for it; neither the CI host nor the reference image has those
// commands (measured 2026-11-28: `command -v` finds setfattr, getfattr, setfacl and getfacl
// nowhere on either). The attribute calls belong to the linkage contract — `AuthFs::xattrs`
// and `AuthFs::set_xattr` (api-0.90) — so the fixture takes them from a stage handle of its
// own, built with the constructor the in-process harness uses. A file system that refuses
// `user.` attributes stops the test, exactly as upstream's `test skipped:` branch does when
// its `setfattr` fails. Upstream's assertions are untouched (08 §1.1).

/// A stage's file-system handle for a fixture. `RunCtx::new` is the harness constructor,
/// under the allow-all grant the in-process tests run under; the paths the upstream tests
/// hand these helpers are absolute (`at.plus_as_string`), so the handle's working directory
/// does not matter.
#[cfg(all(unix, not(any(target_vendor = "apple", target_os = "openbsd"))))]
fn fixture_fs() -> gvnix_applet_api::AuthFs {
    gvnix_applet_api::RunCtx::new(
        std::env::current_dir().expect("current_dir"),
        Default::default(),
        0,
        std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
    )
    .fs()
    .clone()
}

/// `setfattr -n NAME -v VALUE PATH`: true when the attribute is on the file. The name is
/// bytes on the wire (04 §6); these fixtures are ASCII.
#[cfg(all(unix, not(any(target_vendor = "apple", target_os = "openbsd"))))]
fn setfattr(name: &str, value: &str, path: &str) -> bool {
    fixture_fs()
        .set_xattr(
            std::path::Path::new(path),
            name.as_bytes(),
            value.as_bytes(),
            true,
        )
        .is_ok()
}

/// `getfattr -n NAME PATH`: does the file hold that attribute? The contract lists a file's
/// attributes with their values, which answers it; the upstream test only asks whether
/// `getfattr` had something to print.
#[cfg(all(unix, not(any(target_vendor = "apple", target_os = "openbsd"))))]
fn getfattr(name: &str, path: &str) -> bool {
    match fixture_fs().xattrs(std::path::Path::new(path), true) {
        Ok(list) => list.iter().any(|(n, _)| n == name.as_bytes()),
        Err(_) => false,
    }
}

/// `setfattr -n NAME -v VALUE PATH` when the answer is *why it was refused*: `None` once the
/// attribute is on the file, its errno otherwise. The port below has to know which refusal
/// a machine produced, because the reference answers the two kinds with two different
/// messages — `ENOTSUP`/`ENODATA` names the destination once, any other errno names the
/// attribute twice (copy.c:700-703, copy.c:765-796) — and which kind a file system gives is
/// its business, not the test's.
#[cfg(all(unix, not(any(target_vendor = "apple", target_os = "openbsd"))))]
fn setfattr_refused(name: &str, value: &str, path: &str) -> Option<i32> {
    fixture_fs()
        .set_xattr(
            std::path::Path::new(path),
            name.as_bytes(),
            value.as_bytes(),
            true,
        )
        .err()
        .map(|e| e.raw_os_error().unwrap_or(0))
}

/// The largest `user.` value this file system puts on a fresh file, as a byte count, or
/// `None` when it takes none at all — asked by bisection, not assumed (12 §2 rule 5). A
/// tmpfs holds close to the kernel's `XATTR_SIZE_MAX` (65535) where ext4 caps near its block
/// size, a few KiB; which side of that line a machine is on is not a number a port may fix.
/// The name is longer than the one the fixture uses, so the answer is never larger than what
/// the fixture's own attribute needs.
#[cfg(all(unix, not(any(target_vendor = "apple", target_os = "openbsd"))))]
fn largest_xattr_value(path: &str) -> Option<usize> {
    let fits = |n: usize| -> bool {
        fixture_fs()
            .set_xattr(
                std::path::Path::new(path),
                b"user.huge.00",
                &vec![b'y'; n],
                true,
            )
            .is_ok()
    };
    if !fits(1) {
        return None;
    }
    let (mut lo, mut hi) = (1usize, 65536usize);
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if fits(mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Some(lo)
}

// GNU `cp -p` preserves mode, ownership, and timestamps but NOT xattrs.
// xattr preservation requires explicit `--preserve=xattr` or `-a`. See #9704.
#[test]
#[cfg(all(
    unix,
    not(any(target_vendor = "apple", target_os = "android", target_os = "openbsd"))
))]
fn test_cp_p_does_not_preserve_xattr_by_default() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    at.touch("src");

    let xattr_key = "user.test_preserve_p";
    if !setfattr(xattr_key, "v", &at.plus_as_string("src")) {
        println!("test skipped: filesystem rejects xattrs");
        return;
    }

    scene
        .ucmd()
        .args(&["-p", &at.plus_as_string("src"), &at.plus_as_string("dst")])
        .succeeds();

    assert!(
        !getfattr(xattr_key, &at.plus_as_string("dst")),
        "cp -p should not preserve xattrs by default, but '{xattr_key}' was copied"
    );
}

#[test]
#[cfg(all(unix, not(any(target_os = "android", target_os = "openbsd"))))]
fn test_cp_preserve_xattr() {
    let (at, mut ucmd) = at_and_ucmd!();
    let src_file = "a";
    let dst_file = "b";

    // Prepare the source file
    at.touch(src_file);
    #[cfg(unix)]
    at.set_mode(src_file, 0o0500);

    // Sleep so that the time stats are different
    sleep(Duration::from_secs(1));

    // TODO: create a destination that does not allow copying of xattr and context
    // Copy
    ucmd.arg(src_file)
        .arg(dst_file)
        .arg("--preserve=xattr")
        .succeeds();

    // FIXME: macos copy keeps the original mtime
    #[cfg(not(any(target_vendor = "apple", target_os = "freebsd")))]
    {
        // Assert that the mode, ownership, and timestamps are *NOT* preserved
        // NOTICE: the ownership is not modified on the src file, because that requires root permissions
        let metadata_src = at.metadata(src_file);
        let metadata_dst = at.metadata(dst_file);
        assert_ne!(metadata_src.mtime(), metadata_dst.mtime());
        // TODO: verify access time as well. It shouldn't change, however, it does change in this test.
    }
}

// android platform will causing stderr = cp: Permission denied (os error 13)
#[test]
fn test_cp_preserve_links_case_1() {
    let (at, mut ucmd) = at_and_ucmd!();

    at.touch("a");
    at.hard_link("a", "b");
    at.mkdir("c");

    ucmd.arg("-d").arg("a").arg("b").arg("c").succeeds();

    assert!(at.dir_exists("c"));
    assert!(at.plus("c").join("a").exists());
    assert!(at.plus("c").join("b").exists());

    #[cfg(unix)]
    {
        let metadata_a = std::fs::metadata(at.subdir.join("c").join("a")).unwrap();
        let metadata_b = std::fs::metadata(at.subdir.join("c").join("b")).unwrap();

        assert_eq!(metadata_a.ino(), metadata_b.ino());
    }
}

#[test]
// android platform will causing stderr = cp: Permission denied (os error 13)
fn test_cp_preserve_links_case_2() {
    let (at, mut ucmd) = at_and_ucmd!();

    at.touch("a");
    at.symlink_file("a", "b");
    at.mkdir("c");

    ucmd.arg("--preserve=links")
        .arg("-R")
        .arg("-H")
        .arg("a")
        .arg("b")
        .arg("c")
        .succeeds();

    assert!(at.dir_exists("c"));
    assert!(at.plus("c").join("a").exists());
    assert!(at.plus("c").join("b").exists());

    #[cfg(unix)]
    {
        let metadata_a = std::fs::metadata(at.subdir.join("c").join("a")).unwrap();
        let metadata_b = std::fs::metadata(at.subdir.join("c").join("b")).unwrap();

        assert_eq!(metadata_a.ino(), metadata_b.ino());
    }
}

#[test]
// android platform will causing stderr = cp: Permission denied (os error 13)
fn test_cp_preserve_links_case_3() {
    let (at, mut ucmd) = at_and_ucmd!();

    at.mkdir("d");
    at.touch("d/a");
    at.symlink_file("d/a", "d/b");

    ucmd.arg("--preserve=links")
        .arg("-R")
        .arg("-L")
        .arg("d")
        .arg("c")
        .succeeds();

    assert!(at.dir_exists("c"));
    assert!(at.plus("c").join("a").exists());
    assert!(at.plus("c").join("b").exists());

    #[cfg(unix)]
    {
        let metadata_a = std::fs::metadata(at.subdir.join("c").join("a")).unwrap();
        let metadata_b = std::fs::metadata(at.subdir.join("c").join("b")).unwrap();

        assert_eq!(metadata_a.ino(), metadata_b.ino());
    }
}

// android platform will causing stderr = cp: Permission denied (os error 13)
#[test]
fn test_cp_preserve_links_case_4() {
    let (at, mut ucmd) = at_and_ucmd!();

    at.mkdir("d");
    at.touch("d/a");
    at.hard_link("d/a", "d/b");

    ucmd.arg("--preserve=links")
        .arg("-R")
        .arg("-L")
        .arg("d")
        .arg("c")
        .succeeds();

    assert!(at.dir_exists("c"));
    assert!(at.plus("c").join("a").exists());
    assert!(at.plus("c").join("b").exists());

    #[cfg(unix)]
    {
        let metadata_a = std::fs::metadata(at.subdir.join("c").join("a")).unwrap();
        let metadata_b = std::fs::metadata(at.subdir.join("c").join("b")).unwrap();

        assert_eq!(metadata_a.ino(), metadata_b.ino());
    }
}

// android platform will causing stderr = cp: Permission denied (os error 13)
#[test]
fn test_cp_preserve_links_case_5() {
    let (at, mut ucmd) = at_and_ucmd!();

    at.mkdir("d");
    at.touch("d/a");
    at.hard_link("d/a", "d/b");

    ucmd.arg("-dR")
        .arg("--no-preserve=links")
        .arg("d")
        .arg("c")
        .succeeds();

    assert!(at.dir_exists("c"));
    assert!(at.plus("c").join("a").exists());
    assert!(at.plus("c").join("b").exists());

    #[cfg(unix)]
    {
        let metadata_a = std::fs::metadata(at.subdir.join("c").join("a")).unwrap();
        let metadata_b = std::fs::metadata(at.subdir.join("c").join("b")).unwrap();

        assert_ne!(metadata_a.ino(), metadata_b.ino());
    }
}

// android platform will causing stderr = cp: Permission denied (os error 13)
#[test]
fn test_cp_preserve_links_case_6() {
    let (at, mut ucmd) = at_and_ucmd!();

    at.touch("a");
    at.hard_link("a", "b");
    at.mkdir("c");

    ucmd.arg("-d").arg("a").arg("b").arg("c").succeeds();

    assert!(at.dir_exists("c"));
    assert!(at.plus("c").join("a").exists());
    assert!(at.plus("c").join("b").exists());

    #[cfg(unix)]
    {
        let metadata_a = std::fs::metadata(at.subdir.join("c").join("a")).unwrap();
        let metadata_b = std::fs::metadata(at.subdir.join("c").join("b")).unwrap();

        assert_eq!(metadata_a.ino(), metadata_b.ino());
    }
}

#[test]
fn test_cp_no_preserve_mode() {
    let (at, mut ucmd) = at_and_ucmd!();

    at.touch("a");
    at.set_mode("a", 0o731);

    ucmd.arg("-a")
        .arg("--no-preserve=mode")
        .arg("a")
        .arg("b")
        .umask(0o077)
        .succeeds();

    assert!(at.file_exists("b"));

    let metadata_b = std::fs::metadata(at.subdir.join("b")).unwrap();
    // gvnix: `uucore::fs::display_permissions` is not a dependency; the mode bits are the
    // same statement, and they are what the reference's `stat -c %a` prints.
    assert_eq!(metadata_b.permissions().mode() & 0o7777, 0o600, "rw-------");
}

#[test]
// For now, disable the test on Windows. Symlinks aren't well support on Windows.
// It works on Unix for now and it works locally when run from a powershell
fn test_cp_deref_folder_to_folder() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    let path_to_new_symlink = at.plus(TEST_COPY_FROM_FOLDER);

    at.symlink_file(
        &path_to_new_symlink
            .join(TEST_HELLO_WORLD_SOURCE)
            .to_string_lossy(),
        &path_to_new_symlink
            .join(TEST_HELLO_WORLD_SOURCE_SYMLINK)
            .to_string_lossy(),
    );

    //using -P -R option
    scene
        .ucmd()
        .arg("-L")
        .arg("-R")
        .arg("-v")
        .arg(TEST_COPY_FROM_FOLDER)
        .arg(TEST_COPY_TO_FOLDER_NEW)
        .succeeds();

    #[cfg(not(windows))]
    {
        let scene2 = TestScenario::new("ls");
        let result = scene2.cmd("ls").arg("-al").arg(path_to_new_symlink).run();
        println!("ls source {}", result.stdout_str());

        let path_to_new_symlink = at.subdir.join(TEST_COPY_TO_FOLDER_NEW);

        let result = scene2.cmd("ls").arg("-al").arg(path_to_new_symlink).run();
        println!("ls dest {}", result.stdout_str());
    }

    #[cfg(windows)]
    {
        // No action as this test is disabled but kept in case we want to
        // try to make it work in the future.
        let a = Command::new("cmd").args(&["/C", "dir"]).output();
        println!("output {a:#?}");

        let a = Command::new("cmd")
            .args(&["/C", "dir", &at.as_string()])
            .output();
        println!("output {a:#?}");

        let a = Command::new("cmd")
            .args(&["/C", "dir", path_to_new_symlink.to_str().unwrap()])
            .output();
        println!("output {a:#?}");

        let path_to_new_symlink = at.subdir.join(TEST_COPY_FROM_FOLDER);

        let a = Command::new("cmd")
            .args(&["/C", "dir", path_to_new_symlink.to_str().unwrap()])
            .output();
        println!("output {a:#?}");

        let path_to_new_symlink = at.subdir.join(TEST_COPY_TO_FOLDER_NEW);

        let a = Command::new("cmd")
            .args(&["/C", "dir", path_to_new_symlink.to_str().unwrap()])
            .output();
        println!("output {a:#?}");
    }

    let path_to_new_symlink = at
        .subdir
        .join(TEST_COPY_TO_FOLDER_NEW)
        .join(TEST_HELLO_WORLD_SOURCE_SYMLINK);
    assert!(
        at.file_exists(
            path_to_new_symlink
                .clone()
                .into_os_string()
                .into_string()
                .unwrap()
        )
    );

    let path_to_new = at.subdir.join(TEST_COPY_TO_FOLDER_NEW_FILE);

    // Check the content of the destination file that was copied.
    let path_to_check = path_to_new.to_str().unwrap();
    assert_eq!(at.read(path_to_check), "Hello, World!\n");

    // Check the content of the symlink
    let path_to_check = path_to_new_symlink.to_str().unwrap();
    assert_eq!(at.read(path_to_check), "Hello, World!\n");
}

#[test]
// For now, disable the test on Windows. Symlinks aren't well support on Windows.
// It works on Unix for now and it works locally when run from a powershell
fn test_cp_no_deref_folder_to_folder() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    let path_to_new_symlink = at.plus(TEST_COPY_FROM_FOLDER);

    at.symlink_file(
        &path_to_new_symlink
            .join(TEST_HELLO_WORLD_SOURCE)
            .to_string_lossy(),
        &path_to_new_symlink
            .join(TEST_HELLO_WORLD_SOURCE_SYMLINK)
            .to_string_lossy(),
    );

    //using -P -R option
    scene
        .ucmd()
        .arg("-P")
        .arg("-R")
        .arg("-v")
        .arg(TEST_COPY_FROM_FOLDER)
        .arg(TEST_COPY_TO_FOLDER_NEW)
        .succeeds();

    #[cfg(not(windows))]
    {
        let scene2 = TestScenario::new("ls");
        let result = scene2.cmd("ls").arg("-al").arg(path_to_new_symlink).run();
        println!("ls source {}", result.stdout_str());

        let path_to_new_symlink = at.subdir.join(TEST_COPY_TO_FOLDER_NEW);

        let result = scene2.cmd("ls").arg("-al").arg(path_to_new_symlink).run();
        println!("ls dest {}", result.stdout_str());
    }

    #[cfg(windows)]
    {
        // No action as this test is disabled but kept in case we want to
        // try to make it work in the future.
        let a = Command::new("cmd").args(&["/C", "dir"]).output();
        println!("output {a:#?}");

        let a = Command::new("cmd")
            .args(&["/C", "dir", &at.as_string()])
            .output();
        println!("output {a:#?}");

        let a = Command::new("cmd")
            .args(&["/C", "dir", path_to_new_symlink.to_str().unwrap()])
            .output();
        println!("output {a:#?}");

        let path_to_new_symlink = at.subdir.join(TEST_COPY_FROM_FOLDER);

        let a = Command::new("cmd")
            .args(&["/C", "dir", path_to_new_symlink.to_str().unwrap()])
            .output();
        println!("output {a:#?}");

        let path_to_new_symlink = at.subdir.join(TEST_COPY_TO_FOLDER_NEW);

        let a = Command::new("cmd")
            .args(&["/C", "dir", path_to_new_symlink.to_str().unwrap()])
            .output();
        println!("output {a:#?}");
    }

    let path_to_new_symlink = at
        .subdir
        .join(TEST_COPY_TO_FOLDER_NEW)
        .join(TEST_HELLO_WORLD_SOURCE_SYMLINK);
    assert!(
        at.is_symlink(
            &path_to_new_symlink
                .clone()
                .into_os_string()
                .into_string()
                .unwrap()
        )
    );

    let path_to_new = at.subdir.join(TEST_COPY_TO_FOLDER_NEW_FILE);

    // Check the content of the destination file that was copied.
    let path_to_check = path_to_new.to_str().unwrap();
    assert_eq!(at.read(path_to_check), "Hello, World!\n");

    // Check the content of the symlink
    let path_to_check = path_to_new_symlink.to_str().unwrap();
    assert_eq!(at.read(path_to_check), "Hello, World!\n");
}

#[test]
fn test_cp_archive() {
    let (at, mut ucmd) = at_and_ucmd!();
    let previous = std::time::SystemTime::now() - Duration::from_secs(3600);
    // set the file creation/modification an hour ago
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(at.plus(TEST_HELLO_WORLD_SOURCE))
        .unwrap();
    file.set_times(
        std_fs::FileTimes::new()
            .set_accessed(previous)
            .set_modified(previous),
    )
    .unwrap();
    ucmd.arg(TEST_HELLO_WORLD_SOURCE)
        .arg("--archive")
        .arg(TEST_HOW_ARE_YOU_SOURCE)
        .succeeds();

    assert_eq!(at.read(TEST_HOW_ARE_YOU_SOURCE), "Hello, World!\n");

    let metadata = std_fs::metadata(at.subdir.join(TEST_HELLO_WORLD_SOURCE)).unwrap();
    let creation = metadata.modified().unwrap();

    let metadata2 = std_fs::metadata(at.subdir.join(TEST_HOW_ARE_YOU_SOURCE)).unwrap();
    let creation2 = metadata2.modified().unwrap();

    let scene2 = TestScenario::new("ls");
    let result = scene2.cmd("ls").arg("-al").arg(at.subdir).succeeds();

    println!("ls dest {}", result.stdout_str());
    assert_eq!(creation, creation2);
}

#[test]
fn test_cp_archive_recursive() {
    let (at, mut ucmd) = at_and_ucmd!();

    // creates
    // dir/1
    // dir/1.link => dir/1
    // dir/2
    // dir/2.link => dir/2

    let file_1 = at.subdir.join(TEST_COPY_TO_FOLDER).join("1");
    let file_1_link = at.subdir.join(TEST_COPY_TO_FOLDER).join("1.link");
    let file_2 = at.subdir.join(TEST_COPY_TO_FOLDER).join("2");
    let file_2_link = at.subdir.join(TEST_COPY_TO_FOLDER).join("2.link");

    at.touch(file_1);
    at.touch(file_2);

    at.symlink_file("1", &file_1_link.to_string_lossy());
    at.symlink_file("2", &file_2_link.to_string_lossy());

    ucmd.arg("--archive")
        .arg(TEST_COPY_TO_FOLDER)
        .arg(TEST_COPY_TO_FOLDER_NEW)
        .succeeds();

    let scene2 = TestScenario::new("ls");
    let result = scene2
        .cmd("ls")
        .arg("-al")
        .arg(at.subdir.join(TEST_COPY_TO_FOLDER))
        .run();

    println!("ls dest {}", result.stdout_str());

    let result = scene2
        .cmd("ls")
        .arg("-al")
        .arg(at.subdir.join(TEST_COPY_TO_FOLDER_NEW))
        .run();

    println!("ls dest {}", result.stdout_str());
    assert!(at.file_exists(at.subdir.join(TEST_COPY_TO_FOLDER_NEW).join("1")));
    assert!(at.file_exists(at.subdir.join(TEST_COPY_TO_FOLDER_NEW).join("2")));

    assert!(
        at.is_symlink(
            &at.subdir
                .join(TEST_COPY_TO_FOLDER_NEW)
                .join("1.link")
                .to_string_lossy()
        )
    );
    assert!(
        at.is_symlink(
            &at.subdir
                .join(TEST_COPY_TO_FOLDER_NEW)
                .join("2.link")
                .to_string_lossy()
        )
    );
}

#[test]
fn test_cp_preserve_timestamps() {
    let (at, mut ucmd) = at_and_ucmd!();
    let previous = std::time::SystemTime::now() - Duration::from_secs(3600);
    // set the file creation/modification an hour ago
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(at.plus(TEST_HELLO_WORLD_SOURCE))
        .unwrap();
    file.set_times(
        std_fs::FileTimes::new()
            .set_accessed(previous)
            .set_modified(previous),
    )
    .unwrap();
    ucmd.arg(TEST_HELLO_WORLD_SOURCE)
        .arg("--preserve=timestamps")
        .arg(TEST_HOW_ARE_YOU_SOURCE)
        .succeeds();

    assert_eq!(at.read(TEST_HOW_ARE_YOU_SOURCE), "Hello, World!\n");

    let metadata = std_fs::metadata(at.subdir.join(TEST_HELLO_WORLD_SOURCE)).unwrap();
    let creation = metadata.modified().unwrap();

    let metadata2 = std_fs::metadata(at.subdir.join(TEST_HOW_ARE_YOU_SOURCE)).unwrap();
    let creation2 = metadata2.modified().unwrap();

    let scene2 = TestScenario::new("ls");
    let result = scene2.cmd("ls").arg("-al").arg(at.subdir).run();

    println!("ls dest {}", result.stdout_str());
    assert_eq!(creation, creation2);
}

#[test]
fn test_cp_no_preserve_timestamps() {
    let (at, mut ucmd) = at_and_ucmd!();
    let previous = std::time::SystemTime::now() - Duration::from_secs(3600);
    // set the file creation/modification an hour ago
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(at.plus(TEST_HELLO_WORLD_SOURCE))
        .unwrap();
    file.set_times(
        std_fs::FileTimes::new()
            .set_accessed(previous)
            .set_modified(previous),
    )
    .unwrap();
    sleep(Duration::from_millis(100));

    ucmd.arg(TEST_HELLO_WORLD_SOURCE)
        .arg("--no-preserve=timestamps")
        .arg(TEST_HOW_ARE_YOU_SOURCE)
        .succeeds();

    assert_eq!(at.read(TEST_HOW_ARE_YOU_SOURCE), "Hello, World!\n");

    let metadata = std_fs::metadata(at.subdir.join(TEST_HELLO_WORLD_SOURCE)).unwrap();
    let creation = metadata.modified().unwrap();

    let metadata2 = std_fs::metadata(at.subdir.join(TEST_HOW_ARE_YOU_SOURCE)).unwrap();
    let creation2 = metadata2.modified().unwrap();

    let scene2 = TestScenario::new("ls");
    let result = scene2.cmd("ls").arg("-al").arg(at.subdir).run();

    println!("ls dest {}", result.stdout_str());
    println!("creation {creation:?} / {creation2:?}");

    assert_ne!(creation, creation2);
    let res = creation
        .elapsed()
        .unwrap()
        .checked_sub(creation2.elapsed().unwrap())
        .unwrap();
    // Some margins with time check
    assert!(res.as_secs() > 3595);
    assert!(res.as_secs() < 3605);
}

// `filetime::FileTime::from_last_{access,modification}_time` panics on WASI
// (the crate has no WASI-specific backend). `cp --preserve=timestamps` must
// instead read timestamps via `Metadata::accessed`/`modified` there. See
// `source_times` in src/uu/cp/src/cp.rs.
#[test]
fn test_cp_preserve_timestamps_wasi() {
    let (at, mut ucmd) = at_and_ucmd!();
    let previous = std::time::SystemTime::now() - Duration::from_secs(3600);
    // set the file creation/modification an hour ago
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(at.plus(TEST_HELLO_WORLD_SOURCE))
        .unwrap();
    file.set_times(
        std::fs::FileTimes::new()
            .set_accessed(previous)
            .set_modified(previous),
    )
    .unwrap();

    ucmd.arg(TEST_HELLO_WORLD_SOURCE)
        .arg("--preserve=timestamps")
        .arg(TEST_HOW_ARE_YOU_SOURCE)
        .succeeds();

    assert_eq!(at.read(TEST_HOW_ARE_YOU_SOURCE), "Hello, World!\n");

    let src_mtime = std::fs::metadata(at.subdir.join(TEST_HELLO_WORLD_SOURCE))
        .unwrap()
        .modified()
        .unwrap();
    let dst_mtime = std::fs::metadata(at.subdir.join(TEST_HOW_ARE_YOU_SOURCE))
        .unwrap()
        .modified()
        .unwrap();
    assert_eq!(src_mtime, dst_mtime);
}

// WASI has no chmod syscall at all, so `fs::set_permissions` always fails
// with ENOSYS there. A plain recursive copy tries to match a freshly
// created destination directory's mode to the source's as a best-effort
// (not explicitly requested) preservation; `cp` must treat ENOSYS the same
// as EOPNOTSUPP and skip it silently instead of erroring out. See
// `is_enotsup_error` in src/uu/cp/src/cp.rs.
#[test]
fn test_cp_preserve_mode_optional_wasi() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.mkdir("src");
    at.touch("src/file");

    ucmd.args(&["-r", "src", "dst"]).succeeds().no_stderr();

    assert!(at.dir_exists("dst"));
    assert!(at.file_exists("dst/file"));
}

#[test]
fn test_cp_target_file_dev_null() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file1 = "/dev/null";
    let file2 = "test_cp_target_file_file_i2";

    at.touch(file2);
    ucmd.arg(file1).arg(file2).succeeds().no_stderr();

    assert!(at.file_exists(file2));
}

#[test]
fn test_cp_one_file_system() {
    use gvnix_test::util::AtPath;
    // gvnix: `walkdir` is not a dependency (card §11). The test only needs to know whether the
    // copy descended into the destination it made, which `AtPath`'s own listing answers.
    let mut scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    // Test must be run as root (or with `sudo -E`)
    if scene.cmd("whoami").run().stdout_str() != "root\n" {
        return;
    }

    let at_src = AtPath::new(&at.plus(TEST_MOUNT_COPY_FROM_FOLDER));
    let at_dst = AtPath::new(&at.plus(TEST_COPY_TO_FOLDER_NEW));

    // Prepare the mount
    at_src.mkdir(TEST_MOUNT_MOUNTPOINT);
    let mountpoint_path = &at_src.plus_as_string(TEST_MOUNT_MOUNTPOINT);

    scene
        .mount_temp_fs(mountpoint_path)
        .expect("mounting tmpfs failed");

    at_src.touch(TEST_MOUNT_OTHER_FILESYSTEM_FILE);

    // Begin testing -x flag
    scene
        .ucmd()
        .arg("-rx")
        .arg(TEST_MOUNT_COPY_FROM_FOLDER)
        .arg(TEST_COPY_TO_FOLDER_NEW)
        .succeeds();

    // Ditch the mount before the asserts
    scene.umount_temp_fs();

    assert!(!at_dst.file_exists(TEST_MOUNT_OTHER_FILESYSTEM_FILE));
    // Check if the other files were copied from the source folder hierarchy
    // gvnix: `walkdir` is not a dependency (card §11); the same walk, with `std`.
    for entry in WalkDirLocal::new(at_src.as_string()) {
        let entry = entry.unwrap();
        let relative_src = entry
            .path()
            .strip_prefix(at_src.as_string())
            .unwrap()
            .to_str()
            .unwrap();

        let ft = entry.file_type();
        match (ft.is_dir(), ft.is_file(), ft.is_symlink()) {
            (true, _, _) => assert!(at_dst.dir_exists(relative_src)),
            (_, true, _) => assert!(at_dst.file_exists(relative_src)),
            (_, _, _) => panic!(),
        }
    }
}

#[test]
fn test_copy_dir_symlink() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.mkdir("dir");
    at.symlink_dir("dir", "dir-link");
    ucmd.args(&["-r", "dir-link", "copy"]).succeeds();
    assert_eq!(at.resolve_link("copy"), "dir");
}

#[test]
fn test_copy_symlink_force() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.touch("file");
    at.symlink_file("file", "file-link");
    at.touch("copy");

    ucmd.args(&["file-link", "copy", "-f", "--no-dereference"])
        .succeeds();
    assert_eq!(at.resolve_link("copy"), "file");
}

#[test]
fn test_no_preserve_mode() {
    use std::os::unix::prelude::MetadataExt;

    const PERMS_ALL: u32 = if cfg!(target_os = "freebsd") {
        // Only the superuser can set the sticky bit on a file.
        0o6777
    } else {
        0o7777
    };

    let (at, mut ucmd) = at_and_ucmd!();
    at.touch("file");
    set_permissions(at.plus("file"), PermissionsExt::from_mode(PERMS_ALL)).unwrap();
    let umask: u16 = 0o022;
    ucmd.arg("file")
        .arg("dest")
        .umask(gvnix_test::nix::libc::mode_t::from(umask))
        .succeeds()
        .no_output();
    // remove sticky bit, setuid and setgid bit; apply umask
    let expected_perms = PERMS_ALL & !0o7000 & u32::from(!umask);
    assert_eq!(
        at.plus("dest").metadata().unwrap().mode() & 0o7777,
        expected_perms
    );
}

#[test]
fn test_preserve_mode() {
    use std::os::unix::prelude::MetadataExt;

    const PERMS_ALL: u32 = if cfg!(target_os = "freebsd") {
        // Only the superuser can set the sticky bit on a file.
        0o6777
    } else {
        0o7777
    };

    let (at, mut ucmd) = at_and_ucmd!();
    at.touch("file");
    set_permissions(at.plus("file"), PermissionsExt::from_mode(PERMS_ALL)).unwrap();
    ucmd.arg("file")
        .arg("dest")
        .arg("-p")
        .succeeds()
        .no_output();
    assert_eq!(
        at.plus("dest").metadata().unwrap().mode() & 0o7777,
        PERMS_ALL
    );
}

#[test]
fn test_canonicalize_symlink() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.mkdir("dir");
    at.touch("dir/file");
    at.relative_symlink_file("../dir/file", "dir/file-ln");
    ucmd.arg("dir/file-ln").arg(".").succeeds().no_output();
}

#[test]
fn test_copy_through_just_created_symlink() {
    for create_t in [true, false] {
        let (at, mut ucmd) = at_and_ucmd!();
        at.mkdir("a");
        at.mkdir("b");
        at.mkdir("c");
        at.relative_symlink_file("../t", "a/1");
        at.write("b/1", "hello");
        if create_t {
            at.write("t", "world");
        }
        ucmd.arg("--no-dereference")
            .arg("a/1")
            .arg("b/1")
            .arg("c")
            .fails()
            .stderr_only(if cfg!(not(windows)) {
                "cp: will not copy 'b/1' through just-created symlink 'c/1'\n"
            } else {
                "cp: will not copy 'b/1' through just-created symlink 'c\\1'\n"
            });
        if create_t {
            assert_eq!(at.read("a/1"), "world");
        }
    }
}

#[test]
fn test_copy_through_dangling_symlink() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.touch("file");
    at.symlink_file("nonexistent", "target");
    ucmd.arg("file")
        .arg("target")
        .fails()
        .stderr_only("cp: not writing through dangling symlink 'target'\n");
}

#[test]
fn test_copy_through_dangling_symlink_no_dereference() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.symlink_file("no-such-file", "dangle");
    ucmd.arg("-P")
        .arg("dangle")
        .arg("d2")
        .succeeds()
        .no_output();
}

#[test]
fn test_cp_symlink_overwrite_detection() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.mkdir("good");
    at.mkdir("tmp");
    at.write("README", "file1");
    at.write("good/README", "file2");

    at.symlink_file("tmp/foo", "tmp/README");
    at.touch("tmp/foo");

    ts.ucmd()
        .arg("README")
        .arg("good/README")
        .arg("tmp")
        .fails()
        .stderr_only(if cfg!(windows) {
            "cp: will not copy 'good/README' through just-created symlink 'tmp\\README'\n"
        } else {
            "cp: will not copy 'good/README' through just-created symlink 'tmp/README'\n"
        });
    let contents = at.read("tmp/foo");
    // None of the files seem to be copied in macos
    if cfg!(not(target_vendor = "apple")) {
        assert_eq!(contents, "file1");
    }
}

#[test]
fn test_cp_dangling_symlink_inside_directory() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.mkdir("good");
    at.mkdir("tmp");
    at.write("README", "file1");
    at.write("good/README", "file2");

    at.symlink_file("foo", "tmp/README");

    ts.ucmd()
        .arg("README")
        .arg("good/README")
        .arg("tmp")
        .fails()
        .stderr_only( if cfg!(windows) {
            "cp: not writing through dangling symlink 'tmp\\README'\ncp: not writing through dangling symlink 'tmp\\README'\n"
        } else {
            "cp: not writing through dangling symlink 'tmp/README'\ncp: not writing through dangling symlink 'tmp/README'\n"
            } );
}

/// Test for copying a dangling symbolic link and its permissions.
#[test]
fn test_copy_through_dangling_symlink_no_dereference_permissions() {
    let (at, mut ucmd) = at_and_ucmd!();
    //               target name    link name
    at.symlink_file("no-such-file", "dangle");
    // to check if access time and modification time didn't change
    sleep(Duration::from_millis(100));
    //          don't dereference the link
    //           |    copy permissions, too
    //           |      |    from the link
    //           |      |      |     to new file d2
    //           |      |      |        |
    //           V      V      V        V
    ucmd.args(&["-P", "-p", "dangle", "d2"])
        .succeeds()
        .no_output();
    assert!(at.symlink_exists("d2"), "symlink wasn't created");

    // `-p` means `--preserve=mode,ownership,timestamps`
    #[cfg(all(unix, not(target_os = "freebsd"), not(target_os = "openbsd")))]
    {
        let metadata1 = at.symlink_metadata("dangle");
        let metadata2 = at.symlink_metadata("d2");
        assert_metadata_eq!(metadata1, metadata2);
    }
}

#[test]
fn test_copy_through_dangling_symlink_no_dereference_2() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.touch("file");
    at.symlink_file("nonexistent", "target");
    ucmd.args(&["-P", "file", "target"])
        .fails()
        .stderr_only("cp: not writing through dangling symlink 'target'\n");
}

/// Test that copy through a dangling symbolic link fails, even with --force.
#[test]
fn test_copy_through_dangling_symlink_force() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.touch("src");
    at.symlink_file("no-such-file", "dest");
    ucmd.args(&["--force", "src", "dest"])
        .fails()
        .stderr_only("cp: not writing through dangling symlink 'dest'\n");
    assert!(!at.file_exists("dest"));
}

#[test]
fn test_cp_archive_on_nonexistent_file() {
    new_ucmd!()
        .arg("-a")
        .arg(TEST_NONEXISTENT_FILE)
        .arg(TEST_EXISTING_FILE)
        .fails()
        .stderr_contains("cannot stat 'nonexistent_file.txt'")
        .stderr_contains("No such file or directory");
}

#[test]
fn test_cp_fifo() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.mkfifo("fifo");
    // Also test that permissions are preserved
    at.set_mode("fifo", 0o731);
    ucmd.arg("--preserve=mode")
        .arg("-r")
        .arg("fifo")
        .arg("fifo2")
        .succeeds()
        .no_output();
    // The FIFO is recreated as a FIFO: `AuthFs::mknod` is api-0.87, the answer to
    // CONTRACT_REQUEST.md §1, so this is upstream's assertion. `display_permissions` below
    // renders the source's own type character.
    let metadata = std::fs::metadata(at.subdir.join("fifo2")).unwrap();
    assert!(metadata.file_type().is_fifo(), "not a FIFO: {metadata:?}");
    assert_eq!(metadata.size(), 0, "the FIFO was read or written");
    let permission = display_permissions(&metadata, 'p');
    assert_eq!(permission, "prwx-wx--x".to_string());
}

#[test]
fn test_cp_fifo_preserve_timestamps() {
    // Preserving timestamps must not open the FIFO: opening a FIFO with no
    // writer blocks forever. If this regresses, the test hangs instead of
    // completing. See the `-a`/`--preserve=timestamps` path in copy_attributes.
    let (at, mut ucmd) = at_and_ucmd!();
    at.mkfifo("pipe");
    at.set_mode("pipe", 0o624);
    ucmd.arg("--preserve=timestamps")
        .arg("-r")
        .arg("pipe")
        .arg("pipe_dup")
        .succeeds()
        .no_output();
    let src_md = std::fs::symlink_metadata(at.subdir.join("pipe")).unwrap();
    let dst_md = std::fs::symlink_metadata(at.subdir.join("pipe_dup")).unwrap();
    assert!(dst_md.file_type().is_fifo(), "not a FIFO: {dst_md:?}");
    assert_eq!(dst_md.mtime(), src_md.mtime(), "mtime is different");
}

#[test]
fn test_cp_recursive_char_device() {
    // gvnix: upstream runs this as an `rstest` case list; the same 2
    // values, unrolled (no `rstest` dependency, card §11).
    for flag in ["-R", "-a"] {
        use gvnix_test::nix::sys::stat::{Mode, SFlag, mknod as nix_mknod};
        use gvnix_test::util::run_ucmd_as_root;
        use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
        let ts = TestScenario::new(util_name!());
        let at = &ts.fixtures;
        let mode = Mode::S_IRUSR | Mode::S_IWUSR | Mode::S_IRGRP;
        if nix_mknod(
            at.plus("null").as_path(),
            SFlag::S_IFCHR,
            mode,
            gvnix_test::nix::sys::stat::makedev(1, 3),
        )
        .is_err()
        {
            print!("Test skipped; creating a char device node requires CAP_MKNOD");
            return;
        }
        if let Ok(result) = run_ucmd_as_root(&ts, &[flag, "null", "null2"]) {
            result.success();
            let null2_metadata = at.plus("null2").metadata().unwrap();
            assert!(null2_metadata.file_type().is_char_device());
            assert_eq!(
                null2_metadata.rdev(),
                at.plus("null").metadata().unwrap().rdev()
            );
            assert_eq!(
                null2_metadata.permissions().mode() & 0o777,
                mode.bits() as u32
            );
        } else {
            print!("Test skipped; copying a char device node requires CAP_MKNOD");
        }
    }
}

#[test]
fn test_cp_recursive_char_device_no_permission() {
    // gvnix: upstream runs this as an `rstest` case list; the same 2
    // values, unrolled (no `rstest` dependency, card §11).
    for flag in ["-R", "-a"] {
        // The reference mknods the character device, and as an ordinary user that call
        // is refused: `cannot create special file 'null2': Operation not permitted`
        // (copy.c:3128-3131), measured in the container and recorded in
        // CONTRACT_REQUEST.md §1. `AuthFs::mknod` (api-0.87) reaches the same errno, so
        // the same words and exit status. As root the call succeeds — that half is
        // `test_cp_recursive_char_device`, which runs it with `run_ucmd_as_root`.
        if gvnix_test::nix::unistd::getuid().is_root() {
            print!("Test skipped; creating a device node as root succeeds");
            return;
        }
        new_ucmd!()
            .args(&[flag, "/dev/null", "null2"])
            .fails()
            .stderr_is("cp: cannot create special file 'null2': Operation not permitted\n");
    }
}

#[test]
fn test_cp_char_device() {
    let (at, mut ucmd) = at_and_ucmd!();
    ucmd.args(&["/dev/null", "null2"]).succeeds().no_stderr();
    assert!(at.plus("null2").metadata().unwrap().file_type().is_file());
    assert_eq!(at.read("null2"), "");
}

#[test]
fn test_cp_recursive_block_device() {
    // gvnix: upstream runs this as an `rstest` case list; the same 2
    // values, unrolled (no `rstest` dependency, card §11).
    for flag in ["-R", "-a"] {
        use gvnix_test::nix::sys::stat::{Mode, SFlag, mknod as nix_mknod};
        use gvnix_test::util::run_ucmd_as_root;
        use std::os::unix::fs::{FileTypeExt, MetadataExt};
        let ts = TestScenario::new(util_name!());
        let at = &ts.fixtures;
        if nix_mknod(
            at.plus("sda").as_path(),
            SFlag::S_IFBLK,
            Mode::S_IRUSR | Mode::S_IWUSR,
            gvnix_test::nix::sys::stat::makedev(8, 0),
        )
        .is_err()
        {
            print!("Test skipped; creating a block device node requires CAP_MKNOD");
            return;
        }
        if let Ok(result) = run_ucmd_as_root(&ts, &[flag, "sda", "sda2"]) {
            result.success();
            let sda2_metadata = at.plus("sda2").metadata().unwrap();
            assert!(sda2_metadata.file_type().is_block_device());
            assert_eq!(
                sda2_metadata.rdev(),
                at.plus("sda").metadata().unwrap().rdev()
            );
        } else {
            print!("Test skipped; copying a block device node requires CAP_MKNOD");
        }
    }
}

#[test]
fn test_cp_block_device_no_permission() {
    use gvnix_test::nix::sys::stat::{Mode, SFlag, mknod as nix_mknod};
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    if nix_mknod(
        at.plus("sda").as_path(),
        SFlag::S_IFBLK,
        Mode::S_IRUSR | Mode::S_IWUSR,
        gvnix_test::nix::sys::stat::makedev(8, 0),
    )
    .is_err()
    {
        print!("Test skipped; creating a block device node requires CAP_MKNOD");
        return;
    }
    ts.ucmd()
        .args(&["-R", "sda", "sda2"])
        .fails()
        .stderr_is("cp: cannot create special file 'sda2': Operation not permitted\n");
}

#[test]
fn test_cp_socket() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.mksocket("socket");
    // Also test that permissions are preserved
    at.set_mode("socket", 0o731);
    ucmd.arg("--preserve=mode")
        .arg("-r")
        .arg("socket")
        .arg("socket2")
        .succeeds()
        .no_output();

    // As above, but the socket branch of copy.c:3125-3131: `mknod` with `S_IFSOCK` and
    // the source's `st_rdev` (0 for a socket). The type and the mode are the reference's.
    let metadata = std::fs::metadata(at.subdir.join("socket2")).unwrap();
    assert!(
        metadata.file_type().is_socket(),
        "not a socket: {metadata:?}"
    );
    assert_eq!(metadata.size(), 0, "data was copied from a socket");
    let permission = display_permissions(&metadata, 's');
    assert_eq!(permission, "srwx-wx--x".to_string());
}

#[cfg(all(unix, not(target_vendor = "apple")))]
fn find_other_group(current: u32) -> Option<u32> {
    // gvnix: `rustix` is not a dependency (card §11); nix, which `gvnix_test` re-exports,
    // says the same thing.
    use gvnix_test::nix::unistd::getgroups;
    // Get the first group that doesn't match current
    getgroups().ok()?.iter().find_map(|group| {
        let gid = group.as_raw();
        (gid != current).then_some(gid)
    })
}

#[cfg(target_vendor = "apple")]
fn find_other_group(_current: u32) -> Option<u32> {
    None
}

#[test]
fn test_cp_r_symlink() {
    let (at, mut ucmd) = at_and_ucmd!();
    // Specifically test copying a link in a subdirectory, as the internal path
    // is slightly different.
    at.mkdir("tmp");
    // Create a symlink to a non-existent file to make sure
    // we don't try to resolve it.
    at.symlink_file("doesnotexist", "tmp/symlink");
    let symlink = at.subdir.join("tmp").join("symlink");

    // If we can find such a group, change the owner to a non-default to test
    // that (group) ownership is preserved.
    // gvnix: this half is not run: the fixture needs `lchown` (the link is dangling on
    // purpose, so `chown` resolves it and answers ENOENT — measured), and `nix` as
    // `gvnix_test` re-exports it has no `lchown` (only `chown`/`at` variants here).
    // Group preservation through a copy is pinned instead by the `-a --preserve=ownership`
    // goldens and by `src/run.rs`'s ownership tests, both run as root by `id`-checked
    // cases; here the link is left at its own group.
    let metadata = std::fs::symlink_metadata(&symlink).unwrap();
    let other_gid = None as Option<u32>;
    _ = metadata;

    // Use -r to make sure we copy the symlink itself
    // --preserve will include ownership
    ucmd.arg("--preserve")
        .arg("-r")
        .arg("tmp")
        .arg("tmp2")
        .succeeds()
        .no_output();

    // Is symlink2 still a symlink, and does it point at the same place?
    assert!(at.is_symlink("tmp2/symlink"));
    let symlink2 = at.subdir.join("tmp2/symlink");
    assert_eq!(
        std::fs::read_link(&symlink).unwrap(),
        std::fs::read_link(&symlink2).unwrap(),
    );

    // If we found a suitable group, is the group correct after the copy.
    if let Some(gid) = other_gid {
        let metadata2 = std::fs::symlink_metadata(&symlink2).unwrap();
        assert_eq!(metadata2.gid(), gid);
    }
}

#[test]
fn test_dir_recursive_copy() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    at.mkdir_all("parent1/child");
    at.mkdir_all("parent2/child1/child2/child3");

    // case-1: copy parent1 -> parent1: should fail
    scene
        .ucmd()
        .arg("-R")
        .arg("parent1")
        .arg("parent1")
        .fails()
        .stderr_contains("cannot copy a directory");
    // case-2: copy parent1 -> parent1/child should fail
    scene
        .ucmd()
        .arg("-R")
        .arg("parent1")
        .arg("parent1/child")
        .fails()
        .stderr_contains("cannot copy a directory");
    // case-3: copy parent1/child -> parent2 should pass
    scene
        .ucmd()
        .arg("-R")
        .arg("parent1/child")
        .arg("parent2")
        .succeeds();
    // case-4: copy parent2/child1/ -> parent2/child1/child2/child3
    scene
        .ucmd()
        .arg("-R")
        .arg("parent2/child1/")
        .arg("parent2/child1/child2/child3")
        .fails()
        .stderr_contains("cannot copy a directory");
}

#[test]
fn test_cp_dir_vs_file() {
    new_ucmd!()
        .arg("-R")
        .arg(TEST_COPY_FROM_FOLDER)
        .arg(TEST_EXISTING_FILE)
        .fails()
        // gvnix: the reference names both operands (copy.c's
        // `cannot overwrite non-directory %s with directory %s`; measured with the same
        // fixture names: `cp: cannot overwrite non-directory 'existing_file.txt'
        // with directory 'hello_dir_with_file/'`).
        .stderr_contains("cannot overwrite non-directory");
}

#[test]
fn test_copy_no_dereference_1() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.mkdir("a");
    at.mkdir("b");
    at.write("a/foo", "bar");
    at.relative_symlink_file("../a/foo", "b/foo");
    ucmd.args(&["-P", "a/foo", "b"]).fails();
}

#[test]
fn test_abuse_existing() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.mkdir("a");
    at.mkdir("b");
    at.mkdir("c");
    at.relative_symlink_file("../t", "a/1");
    at.write("b/1", "hello");
    at.relative_symlink_file("../t", "c/1");
    at.write("t", "i");
    ucmd.args(&["-dR", "a/1", "b/1", "c"])
        .fails()
        .stderr_contains(format!(
            "will not copy 'b/1' through just-created symlink 'c{}1'",
            if cfg!(windows) { "\\" } else { "/" }
        ));
    assert_eq!(at.read("t"), "i");
}

#[test]
fn test_copy_same_symlink_no_dereference() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.relative_symlink_file("t", "a");
    at.relative_symlink_file("t", "b");
    at.touch("t");
    ucmd.args(&["-d", "a", "b"]).succeeds();
}

#[test]
fn test_copy_same_symlink_no_dereference_dangling() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.relative_symlink_file("t", "a");
    at.relative_symlink_file("t", "b");
    ucmd.args(&["-d", "a", "b"]).succeeds();
}

// TODO: enable for Android, when #3477 solved
#[test]
fn test_cp_parents_2_dirs() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.mkdir_all("a/b/c");
    at.mkdir("d");
    ucmd.args(&["-a", "--parents", "a/b/c", "d"])
        .succeeds()
        .no_output();
    assert!(at.dir_exists("d/a/b/c"));
}

#[test]
fn test_cp_parents_2() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.mkdir_all("a/b");
    at.touch("a/b/c");
    at.mkdir("d");
    #[cfg(not(windows))]
    let expected_stdout = "a -> d/a\na/b -> d/a/b\n'a/b/c' -> 'd/a/b/c'\n";
    #[cfg(windows)]
    let expected_stdout = "a -> d\\a\na/b -> d\\a/b\n'a/b/c' -> 'd\\a/b/c'\n";
    ucmd.args(&["--verbose", "--parents", "a/b/c", "d"])
        .succeeds()
        .stdout_only(expected_stdout);
    assert!(at.file_exists("d/a/b/c"));
}

#[test]
fn test_cp_parents_2_link() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.mkdir_all("a/b");
    at.touch("a/b/c");
    at.mkdir("d");
    at.relative_symlink_file("b", "a/link");
    #[cfg(not(windows))]
    let expected_stdout = "a -> d/a\na/link -> d/a/link\n'a/link/c' -> 'd/a/link/c'\n";
    #[cfg(windows)]
    let expected_stdout = "a -> d\\a\na/link -> d\\a/link\n'a/link/c' -> 'd\\a/link/c'\n";
    ucmd.args(&["--verbose", "--parents", "a/link/c", "d"])
        .succeeds()
        .stdout_only(expected_stdout);
    assert!(at.dir_exists("d/a/link"));
    assert!(!at.symlink_exists("d/a/link"));
    assert!(at.file_exists("d/a/link/c"));
}

#[test]
fn test_cp_parents_2_dir() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.mkdir_all("a/b/c");
    at.mkdir("d");
    #[cfg(not(windows))]
    let expected_stdout = "a -> d/a\na/b -> d/a/b\n'a/b/c' -> 'd/a/b/c'\n";
    #[cfg(windows)]
    let expected_stdout = "a -> d\\a\na/b -> d\\a/b\n'a/b/c' -> 'd\\a/b\\c'\n";
    ucmd.args(&["--verbose", "-r", "--parents", "a/b/c", "d"])
        .succeeds()
        .stdout_only(expected_stdout);
    assert!(at.dir_exists("d/a/b/c"));
}

#[test]
fn test_cp_parents_2_deep_dir() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.mkdir_all("a/b/c");
    at.mkdir_all("d/e");
    #[cfg(not(windows))]
    let expected_stdout = "a -> d/e/a\na/b -> d/e/a/b\n'a/b/c' -> 'd/e/a/b/c'\n";
    #[cfg(windows)]
    let expected_stdout = "a -> d/e\\a\na/b -> d/e\\a/b\n'a/b/c' -> 'd/e\\a/b\\c'\n";
    ucmd.args(&["--verbose", "-r", "--parents", "a/b/c", "d/e"])
        .succeeds()
        .stdout_only(expected_stdout);
    assert!(at.dir_exists("d/e/a/b/c"));
}

#[test]
fn test_cp_copy_symlink_contents_recursive() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.mkdir("src-dir");
    at.mkdir("dest-dir");
    at.write("f", "f");
    at.relative_symlink_file("f", "slink");
    at.relative_symlink_file("no-file", &path_concat!("src-dir", "slink"));
    ucmd.args(&["-H", "-R", "slink", "src-dir", "dest-dir"])
        .succeeds();
    assert!(at.dir_exists("src-dir"));
    assert!(at.dir_exists("dest-dir"));
    assert!(at.dir_exists(&path_concat!("dest-dir", "src-dir")));
    let regular_file = path_concat!("dest-dir", "slink");
    assert!(!at.symlink_exists(&regular_file) && at.file_exists(&regular_file));
    assert_eq!(at.read(&regular_file), "f");
}

#[test]
fn test_cp_mode_symlink() {
    for from in ["file", "slink", "slink2"] {
        let (at, mut ucmd) = at_and_ucmd!();
        at.write("file", "f");
        at.relative_symlink_file("file", "slink");
        at.relative_symlink_file("slink", "slink2");
        ucmd.args(&["-s", "-L", from, "z"]).succeeds();
        assert!(at.symlink_exists("z"));
        assert_eq!(at.read_symlink("z"), from);
    }
}

// Android doesn't allow creating hard links
#[test]
fn test_cp_mode_hardlink() {
    for from in ["file", "slink", "slink2"] {
        let (at, mut ucmd) = at_and_ucmd!();
        at.write("file", "f");
        at.relative_symlink_file("file", "slink");
        at.relative_symlink_file("slink", "slink2");
        ucmd.args(&["--link", "-L", from, "z"]).succeeds();
        assert!(at.file_exists("z") && !at.symlink_exists("z"));
        assert_eq!(at.read("z"), "f");
        // checking that it's the same hard link
        at.append("z", "g");
        assert_eq!(at.read("file"), "fg");
    }
}

// Android doesn't allow creating hard links
#[test]
fn test_cp_mode_hardlink_no_dereference() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.write("file", "f");
    at.relative_symlink_file("file", "slink");
    at.relative_symlink_file("slink", "slink2");
    ucmd.args(&["--link", "-P", "slink2", "z"]).succeeds();
    assert!(at.symlink_exists("z"));
    assert_eq!(at.read_symlink("z"), "slink");
}

#[test]
fn test_remove_destination_with_destination_being_a_hardlink_to_source() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "file";
    let hardlink = "hardlink";

    at.touch(file);
    at.hard_link(file, hardlink);

    ucmd.args(&["--remove-destination", file, hardlink])
        .succeeds();

    assert_eq!("", at.resolve_link(hardlink));
    assert!(at.file_exists(file));
    assert!(at.file_exists(hardlink));
}

#[test]
fn test_remove_destination_with_destination_being_relative_path_of_source() {
    let (at, mut ucmd) = at_and_ucmd!();
    let source = "a";
    let dest = "./a";
    at.write(source, "hello");

    ucmd.args(&["--remove-destination", source, dest])
        .fails()
        .stderr_contains("are the same file");

    assert!(at.file_exists(source));
    assert_eq!(at.read(source), "hello");
}

#[test]
fn test_remove_destination_with_destination_being_a_symlink_to_source() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "file";
    let symlink = "symlink";

    at.touch(file);
    at.symlink_file(file, symlink);

    ucmd.args(&["--remove-destination", file, symlink])
        .succeeds();
    assert!(!at.symlink_exists(symlink));
    assert!(at.file_exists(file));
    assert!(at.file_exists(symlink));
}

#[test]
fn test_remove_destination_symbolic_link_loop() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.symlink_file("loop", "loop");
    at.plus("loop");
    at.touch("f");
    ucmd.args(&["--remove-destination", "f", "loop"])
        .succeeds()
        .no_output();
    assert!(at.file_exists("loop"));
}

#[test]
fn test_cp_symbolic_link_loop() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.symlink_file("loop", "loop");
    at.plus("loop");
    at.touch("f");
    ucmd.args(&["-f", "f", "loop"]).succeeds().no_output();
    assert!(at.file_exists("loop"));
}

/// Test that copying a directory to itself is disallowed.
#[test]
fn test_copy_directory_to_itself_disallowed() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.mkdir("d");
    #[cfg(not(windows))]
    let expected = "cp: cannot copy a directory, 'd', into itself, 'd/d'\n";
    #[cfg(windows)]
    let expected = "cp: cannot copy a directory, 'd', into itself, 'd\\d'\n";
    ucmd.args(&["-R", "d", "d"]).fails().stderr_only(expected);
}

/// Test that copying a nested directory to itself is disallowed.
#[test]
fn test_copy_nested_directory_to_itself_disallowed() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.mkdir("a");
    at.mkdir("a/b");
    at.mkdir("a/b/c");
    #[cfg(not(windows))]
    let expected = "cp: cannot copy a directory, 'a/b', into itself, 'a/b/c/b'\n";
    #[cfg(windows)]
    let expected = "cp: cannot copy a directory, 'a/b', into itself, 'a/b/c\\b'\n";
    ucmd.args(&["-R", "a/b", "a/b/c"])
        .fails()
        .stderr_only(expected);
}

/// Test for preserving permissions when copying a directory.
#[test]
fn test_copy_dir_preserve_permissions() {
    // Create a directory that has some non-default permissions.
    let (at, mut ucmd) = at_and_ucmd!();
    at.mkdir("d1");
    at.set_mode("d1", 0o0500);

    // Copy the directory, preserving those permissions.
    //
    //         preserve permissions (mode, ownership, timestamps)
    //            |    copy directories recursively
    //            |      |   from this source directory
    //            |      |    |   to this destination
    //            |      |    |     |
    //            V      V    V     V
    ucmd.args(&["-p", "-R", "d1", "d2"]).succeeds().no_output();
    assert!(at.dir_exists("d2"));

    // Assert that the permissions are preserved.
    let metadata1 = at.metadata("d1");
    let metadata2 = at.metadata("d2");
    assert_metadata_eq!(metadata1, metadata2);
}

/// cp should preserve attributes of subdirectories when copying recursively.
#[test]
fn test_copy_dir_preserve_subdir_permissions() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.mkdir("a1");
    at.mkdir("a1/a2");
    // Use different permissions for a better test
    at.set_mode("a1/a2", 0o0555);
    at.set_mode("a1", 0o0777);

    ucmd.args(&["-p", "-r", "a1", "b1"]).succeeds().no_output();

    // Make sure everything is preserved
    assert!(at.dir_exists("b1"));
    assert!(at.dir_exists("b1/a2"));
    assert_metadata_eq!(at.metadata("a1"), at.metadata("b1"));
    assert_metadata_eq!(at.metadata("a1/a2"), at.metadata("b1/a2"));
}

/// cp should successfully copy a read-only source directory containing files.
/// Regression test: build_dir previously created the destination with the source's
/// read-only mode, causing EPERM when copying files into it.
#[test]
fn test_copy_dir_preserve_readonly_source_with_files() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.mkdir("src");
    at.write("src/file.txt", "hello");
    at.set_mode("src", 0o0555);

    ucmd.args(&["-p", "-r", "src", "dest"])
        .succeeds()
        .no_output();

    assert!(at.dir_exists("dest"));
    assert_eq!(at.read("dest/file.txt"), "hello");
    assert_metadata_eq!(at.metadata("src"), at.metadata("dest"));
}

/// Test for preserving permissions when copying a directory, even in
/// the face of an inaccessible file in that directory.
#[test]
fn test_copy_dir_preserve_permissions_inaccessible_file() {
    // Create a directory that has some non-default permissions and
    // contains an inaccessible file.
    let (at, mut ucmd) = at_and_ucmd!();
    at.mkdir("d1");
    at.touch("d1/f");
    at.set_mode("d1/f", 0);
    at.set_mode("d1", 0o0500);

    // Copy the directory, preserving those permissions. There should
    // be an error message that the file `d1/f` is inaccessible.
    //
    //         preserve permissions (mode, ownership, timestamps)
    //            |    copy directories recursively
    //            |      |   from this source directory
    //            |      |    |   to this destination
    //            |      |    |     |
    //            V      V    V     V
    ucmd.args(&["-p", "-R", "d1", "d2"])
        .fails_with_code(1)
        // gvnix: the errno's own text (gnulib prints `strerror` verbatim:
        // "Permission denied"); measured with the reference.
        .stderr_only("cp: cannot open 'd1/f' for reading: Permission denied\n");
    assert!(at.dir_exists("d2"));
    assert!(!at.file_exists("d2/f"));

    // Assert that the permissions are preserved.
    let metadata1 = at.metadata("d1");
    let metadata2 = at.metadata("d2");
    assert_metadata_eq!(metadata1, metadata2);
}

/// Test that copying file to itself with forced backup succeeds.
#[test]
fn test_same_file_force() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.touch("f");
    ucmd.args(&["--force", "f", "f"])
        .fails()
        .stderr_only("cp: 'f' and 'f' are the same file\n");
    assert!(!at.file_exists("f~"));
}

/// Test for preserving attributes of a hard link in a directory.
#[test]
fn test_preserve_hardlink_attributes_in_directory() {
    let (at, mut ucmd) = at_and_ucmd!();

    // The source directory tree.
    at.mkdir("src");
    at.touch("src/f");
    at.hard_link("src/f", "src/link");

    // The destination directory tree.
    //
    // The file `f` already exists, but the `link` does not.
    at.mkdir_all("dest/src");
    at.touch("dest/src/f");

    ucmd.args(&["-a", "src", "dest"]).succeeds().no_output();

    // The hard link should now appear in the destination directory tree.
    //
    // A hard link should have the same inode as the target file.
    at.file_exists("dest/src/link");
    #[cfg(all(unix, not(target_os = "freebsd"), not(target_os = "openbsd")))]
    assert_eq!(
        at.metadata("dest/src/f").ino(),
        at.metadata("dest/src/link").ino()
    );
}

#[test]
fn test_hard_link_file() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.touch("src");
    at.touch("dest");
    ucmd.args(&["-f", "--link", "src", "dest"])
        .succeeds()
        .no_output();
    #[cfg(all(unix, not(target_os = "freebsd"), not(target_os = "openbsd")))]
    assert_eq!(at.metadata("src").ino(), at.metadata("dest").ino());
}

#[test]
fn test_symbolic_link_file() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.touch("src");
    at.touch("dest");
    ucmd.args(&["-f", "--symbolic-link", "src", "dest"])
        .succeeds()
        .no_output();
    assert_eq!(
        std::fs::read_link(at.plus("dest")).unwrap(),
        Path::new("src")
    );
}

#[test]
fn test_src_base_dot() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    at.mkdir("x");
    at.mkdir("y");
    ts.ucmd()
        .current_dir(at.plus("y"))
        .args(&["--verbose", "-r", "../x/.", "."])
        .succeeds()
        .no_output();
    assert!(!at.dir_exists("y/x"));
}

#[cfg(target_os = "linux")]
fn non_utf8_name(suffix: &str) -> OsString {
    use std::os::unix::ffi::OsStringExt;
    let mut name = OsString::from_vec(vec![0xff, 0xff]);
    name.push(suffix);
    name
}

#[test]
fn test_non_utf8_src() {
    let (at, mut ucmd) = at_and_ucmd!();
    let src = non_utf8_name("src");
    std::fs::File::create(at.plus(&src)).unwrap();
    ucmd.args(&[src, "dest".into()]).succeeds().no_output();
    assert!(at.file_exists("dest"));
}

#[test]
fn test_non_utf8_dest() {
    let (at, mut ucmd) = at_and_ucmd!();
    let dest = non_utf8_name("dest");
    ucmd.args(&[TEST_HELLO_WORLD_SOURCE.as_ref(), &*dest])
        .succeeds()
        .no_output();
    assert!(at.file_exists(dest));
}

#[test]
fn test_non_utf8_target() {
    let (at, mut ucmd) = at_and_ucmd!();
    let dest = non_utf8_name("dest");
    at.mkdir(&dest);
    ucmd.args(&["-t".as_ref(), &*dest, TEST_HELLO_WORLD_SOURCE.as_ref()])
        .succeeds()
        .no_output();
    let mut copied_file = PathBuf::from(dest);
    copied_file.push(TEST_HELLO_WORLD_SOURCE);
    assert!(at.file_exists(copied_file));
}

#[test]
fn test_cp_archive_on_directory_ending_dot() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.mkdir("dir1");
    at.mkdir("dir2");
    at.touch("dir1/file");
    ucmd.args(&["-a", "dir1/.", "dir2"]).succeeds();
    assert!(at.file_exists("dir2/file"));
}

#[test]
fn test_cp_only_source_no_target() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    at.touch("a");
    ts.ucmd().arg("a").fails().stderr_contains(format!(
        // gvnix: `uucore::display::Quotable` is not a dependency; the reference quotes with
        // plain single quotes in the C locale its container runs in.
        "missing destination file operand after 'a'"
    ));
}

#[test]
fn test_cp_dest_no_permissions() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.touch("valid.txt");
    at.touch("invalid_perms.txt");
    at.set_readonly("invalid_perms.txt");

    ts.ucmd()
        .args(&["valid.txt", "invalid_perms.txt"])
        .fails()
        .stderr_contains("invalid_perms.txt")
        .stderr_contains("denied");
}

/// Test readonly destination behavior in recursive directory copy
#[test]
fn test_cp_readonly_dest_recursive() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.mkdir("source_dir");
    at.mkdir("dest_dir");
    at.write("source_dir/file.txt", "source content");
    at.write("dest_dir/file.txt", "original content");
    at.set_readonly("dest_dir/file.txt");

    ts.ucmd().args(&["-r", "source_dir", "dest_dir"]).succeeds();

    assert_eq!(at.read("dest_dir/file.txt"), "original content");
}

/// Test copying to readonly file when another file exists
#[test]
fn test_cp_readonly_dest_with_existing_file() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.write("source.txt", "source content");
    at.write("readonly_dest.txt", "original content");
    at.write("other_file.txt", "other content");
    at.set_readonly("readonly_dest.txt");

    ts.ucmd()
        .args(&["source.txt", "readonly_dest.txt"])
        .fails()
        .stderr_contains("readonly_dest.txt")
        .stderr_contains("denied");

    assert_eq!(at.read("readonly_dest.txt"), "original content");
    assert_eq!(at.read("other_file.txt"), "other content");
}

/// Test readonly source file (should work fine)
#[test]
fn test_cp_readonly_source() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.write("readonly_source.txt", "source content");
    at.write("dest.txt", "dest content");
    at.set_readonly("readonly_source.txt");

    ts.ucmd()
        .args(&["readonly_source.txt", "dest.txt"])
        .succeeds();

    assert_eq!(at.read("dest.txt"), "source content");
}

/// Test readonly source and destination (should fail)
#[test]
fn test_cp_readonly_source_and_dest() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.write("readonly_source.txt", "source content");
    at.write("readonly_dest.txt", "original content");
    at.set_readonly("readonly_source.txt");
    at.set_readonly("readonly_dest.txt");

    ts.ucmd()
        .args(&["readonly_source.txt", "readonly_dest.txt"])
        .fails()
        .stderr_contains("readonly_dest.txt")
        .stderr_contains("denied");

    assert_eq!(at.read("readonly_dest.txt"), "original content");
}

#[test]
fn test_cp_cannot_create_regular_file() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.write("source.txt", "hello");
    ucmd.arg("source.txt")
        .arg("/dev/null/n.txt")
        .fails_with_code(1)
        // gvnix: the reference stats the name first and reports that ENOTDIR (measured:
        // `cargo xtask gnu-run cp -- /dev/null/n.txt x` → `cannot stat '…': Not a
        // directory`), which is what we print; upstream words it as a creation failure.
        .stderr_contains("cp: cannot stat '/dev/null/n.txt': Not a directory");
}

#[test]
fn test_cp_path_ends_with_terminator() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    at.mkdir("a");
    ts.ucmd().arg("-r").arg("-T").arg("a").arg("e/").succeeds();
}

#[test]
fn test_cp_no_such() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    at.touch("b");
    ts.ucmd()
        .arg("b")
        .arg("no-such/")
        .fails()
        // gvnix: the reference's message and errno (measured:
        // `cp b no-such/` → `cannot create regular file 'no-such/': Not a directory`).
        .stderr_is("cp: cannot create regular file 'no-such/': Not a directory\n");
}

#[cfg_attr(
    wasi_runner,
    ignore = "WASI: /sys and /proc virtual files are not exposed to the sandbox"
)]
// A file that stats as zero-sized but still returns data (/proc entries)
// is probed for content by reading from it. The copy reuses that same
// descriptor, so it has to start over at offset 0 -- otherwise everything
// the probe consumed is dropped and the destination ends up empty. The
// --debug tests above only look at the reported strategy, not the bytes.
#[cfg(test)]
/// contains the test for cp when the source and destination points to the same file
mod same_file {

    use gvnix_test::util::TestScenario;
    use gvnix_test::util_name;
    use std::os::unix::fs::MetadataExt;

    const FILE_NAME: &str = "foo";
    const SYMLINK_NAME: &str = "symlink";
    const CONTENTS: &str = "abcd";

    // the following tests tries to copy a file to the symlink of the same file with
    // various options
    #[test]
    fn test_same_file_from_file_to_symlink() {
        for option in ["-d", "-f", "-df"] {
            let scene = TestScenario::new(util_name!());
            let at = &scene.fixtures;
            at.write(FILE_NAME, CONTENTS);
            at.symlink_file(FILE_NAME, SYMLINK_NAME);
            scene
                .ucmd()
                .args(&[option, FILE_NAME, SYMLINK_NAME])
                .fails()
                .stderr_contains("'foo' and 'symlink' are the same file");
            assert!(at.symlink_exists(SYMLINK_NAME));
            assert_eq!(FILE_NAME, at.resolve_link(SYMLINK_NAME));
            assert!(at.file_exists(FILE_NAME));
            assert_eq!(at.read(FILE_NAME), CONTENTS);
        }
    }

    #[test]
    fn test_same_file_from_file_to_symlink_with_rem_option() {
        let scene = TestScenario::new(util_name!());
        let at = &scene.fixtures;
        at.write(FILE_NAME, CONTENTS);
        at.symlink_file(FILE_NAME, SYMLINK_NAME);
        scene
            .ucmd()
            .args(&["--rem", FILE_NAME, SYMLINK_NAME])
            .succeeds();
        assert!(at.file_exists(SYMLINK_NAME));
        assert_eq!(at.read(FILE_NAME), CONTENTS);
        assert!(at.file_exists(FILE_NAME));
        assert_eq!(at.read(FILE_NAME), CONTENTS);
    }

    #[test]
    fn test_same_file_from_file_to_symlink_with_link_option() {
        for option in ["-l", "-dl"] {
            let scene = TestScenario::new(util_name!());
            let at = &scene.fixtures;
            at.write(FILE_NAME, CONTENTS);
            at.symlink_file(FILE_NAME, SYMLINK_NAME);
            scene
                .ucmd()
                .args(&[option, FILE_NAME, SYMLINK_NAME])
                .fails()
                .stderr_contains("cp: cannot create hard link 'symlink' to 'foo'");
            assert!(at.symlink_exists(SYMLINK_NAME));
            assert_eq!(FILE_NAME, at.resolve_link(SYMLINK_NAME));
            assert!(at.file_exists(FILE_NAME));
            assert_eq!(at.read(FILE_NAME), CONTENTS);
        }
    }

    #[test]
    fn test_same_file_from_file_to_symlink_with_options_link_and_force() {
        for option in ["-fl", "-dfl"] {
            let scene = TestScenario::new(util_name!());
            let at = &scene.fixtures;
            at.write(FILE_NAME, CONTENTS);
            at.symlink_file(FILE_NAME, SYMLINK_NAME);
            scene
                .ucmd()
                .args(&[option, FILE_NAME, SYMLINK_NAME])
                .succeeds();
            assert!(at.file_exists(FILE_NAME));
            assert!(at.file_exists(SYMLINK_NAME));
            assert_eq!(at.read(FILE_NAME), CONTENTS);
        }
    }

    #[test]
    fn test_same_file_from_file_to_symlink_with_options_symlink() {
        let scene = TestScenario::new(util_name!());
        let at = &scene.fixtures;
        at.write(FILE_NAME, CONTENTS);
        at.symlink_file(FILE_NAME, SYMLINK_NAME);
        scene
            .ucmd()
            .args(&["-s", FILE_NAME, SYMLINK_NAME])
            .fails()
            // gvnix: the reference's words, with the errno (copy.c's
            // `cannot create symbolic link %s to %s`, measured): upstream says
            // `cannot symlink`; we and GNU say `cannot create symbolic link …`.
            .stderr_contains("cp: cannot create symbolic link 'symlink' to 'foo': File exists");
        assert!(at.file_exists(FILE_NAME));
        assert!(at.symlink_exists(SYMLINK_NAME));
        assert_eq!(FILE_NAME, at.resolve_link(SYMLINK_NAME));
        assert_eq!(at.read(FILE_NAME), CONTENTS);
    }

    #[test]
    fn test_same_file_from_file_to_symlink_with_options_symlink_and_force() {
        let scene = TestScenario::new(util_name!());
        let at = &scene.fixtures;
        at.write(FILE_NAME, CONTENTS);
        at.symlink_file(FILE_NAME, SYMLINK_NAME);
        scene
            .ucmd()
            .args(&["-sf", FILE_NAME, SYMLINK_NAME])
            .succeeds();
        assert!(at.file_exists(FILE_NAME));
        assert!(at.symlink_exists(SYMLINK_NAME));
        assert_eq!(FILE_NAME, at.resolve_link(SYMLINK_NAME));
        assert_eq!(at.read(FILE_NAME), CONTENTS);
    }
    // the following tests tries to copy a symlink to the file that symlink points to with
    // various options
    #[test]
    fn test_same_file_from_symlink_to_file() {
        for option in ["-d", "-f", "-df", "--rem"] {
            let scene = TestScenario::new(util_name!());
            let at = &scene.fixtures;
            at.write(FILE_NAME, CONTENTS);
            at.symlink_file(FILE_NAME, SYMLINK_NAME);
            scene
                .ucmd()
                .args(&[option, SYMLINK_NAME, FILE_NAME])
                .fails()
                .stderr_contains("'symlink' and 'foo' are the same file");
            assert!(at.file_exists(FILE_NAME));
            assert!(at.symlink_exists(SYMLINK_NAME));
            assert_eq!(FILE_NAME, at.resolve_link(SYMLINK_NAME));
            assert_eq!(at.read(FILE_NAME), CONTENTS);
        }
    }

    #[test]
    fn test_same_file_from_symlink_to_file_with_option_symlink() {
        for option in ["-s", "-sf"] {
            let scene = TestScenario::new(util_name!());
            let at = &scene.fixtures;
            at.write(FILE_NAME, CONTENTS);
            at.symlink_file(FILE_NAME, SYMLINK_NAME);
            scene
                .ucmd()
                .args(&[option, SYMLINK_NAME, FILE_NAME])
                .fails()
                .stderr_contains("'symlink' and 'foo' are the same file");
            assert!(at.file_exists(FILE_NAME));
            assert!(at.symlink_exists(SYMLINK_NAME));
            assert_eq!(FILE_NAME, at.resolve_link(SYMLINK_NAME));
            assert_eq!(at.read(FILE_NAME), CONTENTS);
        }
    }

    // the following tests tries to copy a file to the same file with various options
    #[test]
    fn test_same_file_from_file_to_file() {
        for option in ["-d", "-f", "-df", "--rem"] {
            let scene = TestScenario::new(util_name!());
            let at = &scene.fixtures;
            at.write(FILE_NAME, CONTENTS);
            scene
                .ucmd()
                .args(&[option, FILE_NAME, FILE_NAME])
                .fails()
                .stderr_contains("'foo' and 'foo' are the same file");
            assert!(at.file_exists(FILE_NAME));
            assert_eq!(at.read(FILE_NAME), CONTENTS);
        }
    }

    #[test]
    fn test_same_file_from_file_to_file_with_options_symlink() {
        for option in ["-s", "-sf"] {
            let scene = TestScenario::new(util_name!());
            let at = &scene.fixtures;
            at.write(FILE_NAME, CONTENTS);
            scene
                .ucmd()
                .args(&[option, FILE_NAME, FILE_NAME])
                .fails()
                .stderr_contains("'foo' and 'foo' are the same file");
            assert!(at.file_exists(FILE_NAME));
            assert_eq!(at.read(FILE_NAME), CONTENTS);
        }
    }

    // the following tests tries to copy a symlink that points to a file to a symlink
    // that points to the same file with various options
    #[test]
    fn test_same_file_from_symlink_to_symlink_with_option_no_deref() {
        for option in ["-d", "-df"] {
            let scene = TestScenario::new(util_name!());
            let at = &scene.fixtures;
            let symlink1 = "sl1";
            let symlink2 = "sl2";
            at.write(FILE_NAME, CONTENTS);
            at.symlink_file(FILE_NAME, symlink1);
            at.symlink_file(FILE_NAME, symlink2);
            scene.ucmd().args(&[option, symlink1, symlink2]).succeeds();
            assert!(at.file_exists(FILE_NAME));
            assert_eq!(at.read(FILE_NAME), CONTENTS);
            assert_eq!(FILE_NAME, at.resolve_link(symlink1));
            assert_eq!(FILE_NAME, at.resolve_link(symlink2));
        }
    }

    #[test]
    fn test_same_file_from_symlink_to_symlink_with_option_force() {
        let scene = TestScenario::new(util_name!());
        let at = &scene.fixtures;
        let symlink1 = "sl1";
        let symlink2 = "sl2";
        at.write(FILE_NAME, CONTENTS);
        at.symlink_file(FILE_NAME, symlink1);
        at.symlink_file(FILE_NAME, symlink2);
        scene
            .ucmd()
            .args(&["-f", symlink1, symlink2])
            .fails()
            .stderr_contains("'sl1' and 'sl2' are the same file");
        assert!(at.file_exists(FILE_NAME));
        assert_eq!(at.read(FILE_NAME), CONTENTS);
        assert_eq!(FILE_NAME, at.resolve_link(symlink1));
        assert_eq!(FILE_NAME, at.resolve_link(symlink2));
    }

    #[test]
    fn test_same_file_from_symlink_to_symlink_with_option_rem() {
        let scene = TestScenario::new(util_name!());
        let at = &scene.fixtures;
        let symlink1 = "sl1";
        let symlink2 = "sl2";
        at.write(FILE_NAME, CONTENTS);
        at.symlink_file(FILE_NAME, symlink1);
        at.symlink_file(FILE_NAME, symlink2);
        scene.ucmd().args(&["--rem", symlink1, symlink2]).succeeds();
        assert!(at.file_exists(FILE_NAME));
        assert_eq!(at.read(FILE_NAME), CONTENTS);
        assert_eq!(FILE_NAME, at.resolve_link(symlink1));
        assert!(at.file_exists(symlink2));
        assert_eq!(at.read(symlink2), CONTENTS);
    }

    #[test]
    fn test_same_file_from_symlink_to_symlink_with_option_link() {
        let scene = TestScenario::new(util_name!());
        let at = &scene.fixtures;
        let symlink1 = "sl1";
        let symlink2 = "sl2";
        at.write(FILE_NAME, CONTENTS);
        at.symlink_file(FILE_NAME, symlink1);
        at.symlink_file(FILE_NAME, symlink2);
        scene
            .ucmd()
            .args(&["-l", symlink1, symlink2])
            .fails()
            .stderr_contains("cannot create hard link 'sl2' to 'sl1'");
        assert!(at.file_exists(FILE_NAME));
        assert_eq!(at.read(FILE_NAME), CONTENTS);
        assert_eq!(FILE_NAME, at.resolve_link(symlink1));
        assert_eq!(FILE_NAME, at.resolve_link(symlink2));
    }

    #[test]
    fn test_same_file_from_symlink_to_symlink_with_option_force_link() {
        let scene = TestScenario::new(util_name!());
        let at = &scene.fixtures;
        let symlink1 = "sl1";
        let symlink2 = "sl2";
        at.write(FILE_NAME, CONTENTS);
        at.symlink_file(FILE_NAME, symlink1);
        at.symlink_file(FILE_NAME, symlink2);
        scene.ucmd().args(&["-fl", symlink1, symlink2]).succeeds();
        assert!(at.file_exists(FILE_NAME));
        assert_eq!(at.read(FILE_NAME), CONTENTS);
        assert_eq!(FILE_NAME, at.resolve_link(symlink1));
        assert!(at.file_exists(symlink2));
        assert_eq!(at.read(symlink2), CONTENTS);
    }

    #[test]
    fn test_same_file_from_symlink_to_symlink_with_option_symlink() {
        let scene = TestScenario::new(util_name!());
        let at = &scene.fixtures;
        let symlink1 = "sl1";
        let symlink2 = "sl2";
        at.write(FILE_NAME, CONTENTS);
        at.symlink_file(FILE_NAME, symlink1);
        at.symlink_file(FILE_NAME, symlink2);
        scene
            .ucmd()
            .args(&["-s", symlink1, symlink2])
            .fails()
            // gvnix: GNU's message, measured (see the note above).
            .stderr_contains("cannot create symbolic link 'sl2' to 'sl1': File exists");
        assert!(at.file_exists(FILE_NAME));
        assert_eq!(at.read(FILE_NAME), CONTENTS);
        assert_eq!(FILE_NAME, at.resolve_link(symlink1));
        assert_eq!(FILE_NAME, at.resolve_link(symlink2));
    }

    #[test]
    fn test_same_file_from_symlink_to_symlink_with_option_symlink_and_force() {
        let scene = TestScenario::new(util_name!());
        let at = &scene.fixtures;
        let symlink1 = "sl1";
        let symlink2 = "sl2";
        at.write(FILE_NAME, CONTENTS);
        at.symlink_file(FILE_NAME, symlink1);
        at.symlink_file(FILE_NAME, symlink2);
        scene.ucmd().args(&["-sf", symlink1, symlink2]).succeeds();
        assert!(at.file_exists(FILE_NAME));
        assert_eq!(at.read(FILE_NAME), CONTENTS);
        assert_eq!(FILE_NAME, at.resolve_link(symlink1));
        assert_eq!(symlink1, at.resolve_link(symlink2));
    }

    #[test]
    fn test_same_symlink_to_itself_no_dereference() {
        let scene = TestScenario::new(util_name!());
        let at = &scene.fixtures;
        at.write(FILE_NAME, CONTENTS);
        at.symlink_file(FILE_NAME, SYMLINK_NAME);
        scene
            .ucmd()
            .args(&["-P", SYMLINK_NAME, SYMLINK_NAME])
            .fails()
            .stderr_contains("are the same file");
    }

    #[test]
    fn test_same_dangling_symlink_to_itself_no_dereference() {
        let scene = TestScenario::new(util_name!());
        let at = &scene.fixtures;
        at.symlink_file("nonexistent_file", SYMLINK_NAME);
        scene
            .ucmd()
            .args(&["-P", SYMLINK_NAME, SYMLINK_NAME])
            .fails()
            .stderr_contains("are the same file");
    }

    // the following tests tries to copy file to a hardlink of the same file with
    // various options
    #[test]
    fn test_same_file_from_file_to_hardlink() {
        for option in ["-d", "-f", "-df"] {
            let scene = TestScenario::new(util_name!());
            let at = &scene.fixtures;
            let hardlink = "hardlink";
            at.write(FILE_NAME, CONTENTS);
            at.hard_link(FILE_NAME, hardlink);

            scene
                .ucmd()
                .args(&[option, FILE_NAME, hardlink])
                .fails()
                .stderr_contains("'foo' and 'hardlink' are the same file");
            assert!(at.file_exists(FILE_NAME));
            assert!(at.file_exists(hardlink));
            assert_eq!(at.read(FILE_NAME), CONTENTS);
        }
    }

    #[test]
    fn test_same_file_from_file_to_hardlink_with_option_rem() {
        let scene = TestScenario::new(util_name!());
        let at = &scene.fixtures;
        let hardlink = "hardlink";
        at.write(FILE_NAME, CONTENTS);
        at.hard_link(FILE_NAME, hardlink);
        scene
            .ucmd()
            .args(&["--rem", FILE_NAME, hardlink])
            .succeeds();
        assert!(at.file_exists(FILE_NAME));
        assert!(at.file_exists(hardlink));
        assert_eq!(at.read(FILE_NAME), CONTENTS);
    }

    #[test]
    fn test_same_file_from_file_to_hardlink_with_option_symlink() {
        for option in ["-s", "-sf"] {
            let scene = TestScenario::new(util_name!());
            let at = &scene.fixtures;
            let hardlink = "hardlink";
            at.write(FILE_NAME, CONTENTS);
            at.hard_link(FILE_NAME, hardlink);
            scene
                .ucmd()
                .args(&[option, FILE_NAME, hardlink])
                .fails()
                .stderr_contains("'foo' and 'hardlink' are the same file");
            assert!(at.file_exists(FILE_NAME));
            assert!(at.file_exists(hardlink));
            assert_eq!(at.read(FILE_NAME), CONTENTS);
        }
    }

    // the following tests tries to copy symlink to a hardlink of the same symlink with
    // various options
    #[test]
    fn test_same_file_from_hard_link_of_symlink_to_symlink() {
        let scene = TestScenario::new(util_name!());
        let at = &scene.fixtures;
        let hardlink_to_symlink = "hlsl";
        at.write(FILE_NAME, CONTENTS);
        at.symlink_file(FILE_NAME, SYMLINK_NAME);
        at.hard_link(SYMLINK_NAME, hardlink_to_symlink);
        scene
            .ucmd()
            .args(&[hardlink_to_symlink, SYMLINK_NAME])
            .fails()
            .stderr_contains("cp: 'hlsl' and 'symlink' are the same file");
        assert!(at.file_exists(FILE_NAME));
        assert!(at.symlink_exists(SYMLINK_NAME));
        assert!(at.symlink_exists(hardlink_to_symlink));
        assert_eq!(FILE_NAME, at.resolve_link(SYMLINK_NAME));
        assert_eq!(FILE_NAME, at.resolve_link(hardlink_to_symlink));
        assert_eq!(at.read(FILE_NAME), CONTENTS);
    }

    #[test]
    fn test_same_file_from_hard_link_of_symlink_to_symlink_with_option_force() {
        let scene = TestScenario::new(util_name!());
        let at = &scene.fixtures;
        let hardlink_to_symlink = "hlsl";
        at.write(FILE_NAME, CONTENTS);
        at.symlink_file(FILE_NAME, SYMLINK_NAME);
        at.hard_link(SYMLINK_NAME, hardlink_to_symlink);
        scene
            .ucmd()
            .args(&["-f", hardlink_to_symlink, SYMLINK_NAME])
            .fails()
            .stderr_contains("cp: 'hlsl' and 'symlink' are the same file");
        assert!(at.file_exists(FILE_NAME));
        assert!(at.symlink_exists(SYMLINK_NAME));
        assert!(at.symlink_exists(hardlink_to_symlink));
        assert_eq!(FILE_NAME, at.resolve_link(SYMLINK_NAME));
        assert_eq!(FILE_NAME, at.resolve_link(hardlink_to_symlink));
        assert_eq!(at.read(FILE_NAME), CONTENTS);
    }

    #[test]
    fn test_same_file_from_hard_link_of_symlink_to_symlink_with_option_no_deref() {
        for option in ["-d", "-df"] {
            let scene = TestScenario::new(util_name!());
            let at = &scene.fixtures;
            let hardlink_to_symlink = "hlsl";
            at.write(FILE_NAME, CONTENTS);
            at.symlink_file(FILE_NAME, SYMLINK_NAME);
            at.hard_link(SYMLINK_NAME, hardlink_to_symlink);
            scene
                .ucmd()
                .args(&[option, hardlink_to_symlink, SYMLINK_NAME])
                .succeeds();
            assert!(at.file_exists(FILE_NAME));
            assert!(at.symlink_exists(SYMLINK_NAME));
            assert!(at.symlink_exists(hardlink_to_symlink));
            assert_eq!(FILE_NAME, at.resolve_link(SYMLINK_NAME));
            assert_eq!(FILE_NAME, at.resolve_link(hardlink_to_symlink));
            assert_eq!(at.read(FILE_NAME), CONTENTS);
        }
    }

    #[test]
    fn test_same_file_from_hard_link_of_symlink_to_symlink_with_option_rem() {
        let scene = TestScenario::new(util_name!());
        let at = &scene.fixtures;
        let hardlink_to_symlink = "hlsl";
        at.write(FILE_NAME, CONTENTS);
        at.symlink_file(FILE_NAME, SYMLINK_NAME);
        at.hard_link(SYMLINK_NAME, hardlink_to_symlink);
        scene
            .ucmd()
            .args(&["--rem", hardlink_to_symlink, SYMLINK_NAME])
            .succeeds();
        assert!(at.file_exists(FILE_NAME));
        assert!(at.file_exists(SYMLINK_NAME));
        assert!(!at.symlink_exists(SYMLINK_NAME));
        assert!(at.symlink_exists(hardlink_to_symlink));
        assert_eq!(FILE_NAME, at.resolve_link(hardlink_to_symlink));
        assert_eq!(at.read(FILE_NAME), CONTENTS);
        assert_eq!(at.read(SYMLINK_NAME), CONTENTS);
    }

    #[test]
    fn test_same_file_from_hard_link_of_symlink_to_symlink_with_option_link() {
        let scene = TestScenario::new(util_name!());
        let at = &scene.fixtures;
        let hardlink_to_symlink = "hlsl";
        at.write(FILE_NAME, CONTENTS);
        at.symlink_file(FILE_NAME, SYMLINK_NAME);
        at.hard_link(SYMLINK_NAME, hardlink_to_symlink);
        scene
            .ucmd()
            .args(&["-l", hardlink_to_symlink, SYMLINK_NAME])
            .fails()
            .stderr_contains("cannot create hard link 'symlink' to 'hlsl'");
        assert!(at.file_exists(FILE_NAME));
        assert!(at.symlink_exists(SYMLINK_NAME));
        assert!(at.symlink_exists(hardlink_to_symlink));
        assert_eq!(FILE_NAME, at.resolve_link(SYMLINK_NAME));
        assert_eq!(FILE_NAME, at.resolve_link(hardlink_to_symlink));
        assert_eq!(at.read(FILE_NAME), CONTENTS);
    }

    #[test]
    fn test_same_file_from_hard_link_of_symlink_to_symlink_with_option_link_and_no_deref() {
        for option in ["-dl", "-dfl"] {
            let scene = TestScenario::new(util_name!());
            let at = &scene.fixtures;
            let hardlink_to_symlink = "hlsl";
            at.write(FILE_NAME, CONTENTS);
            at.symlink_file(FILE_NAME, SYMLINK_NAME);
            at.hard_link(SYMLINK_NAME, hardlink_to_symlink);
            scene
                .ucmd()
                .args(&[option, hardlink_to_symlink, SYMLINK_NAME])
                .succeeds();
            assert!(at.file_exists(FILE_NAME));
            assert!(at.symlink_exists(SYMLINK_NAME));
            assert!(at.symlink_exists(hardlink_to_symlink));
            assert_eq!(FILE_NAME, at.resolve_link(SYMLINK_NAME));
            assert_eq!(FILE_NAME, at.resolve_link(hardlink_to_symlink));
            assert_eq!(at.read(FILE_NAME), CONTENTS);
        }
    }

    #[test]
    fn test_same_file_from_hard_link_of_symlink_to_symlink_with_option_link_and_force() {
        let scene = TestScenario::new(util_name!());
        let at = &scene.fixtures;
        let hardlink_to_symlink = "hlsl";
        at.write(FILE_NAME, CONTENTS);
        at.symlink_file(FILE_NAME, SYMLINK_NAME);
        at.hard_link(SYMLINK_NAME, hardlink_to_symlink);
        scene
            .ucmd()
            .args(&["-fl", hardlink_to_symlink, SYMLINK_NAME])
            .succeeds();
        assert!(at.file_exists(FILE_NAME));
        assert!(at.file_exists(SYMLINK_NAME));
        assert!(!at.symlink_exists(SYMLINK_NAME));
        assert!(at.symlink_exists(hardlink_to_symlink));
        assert_eq!(FILE_NAME, at.resolve_link(hardlink_to_symlink));
        assert_eq!(at.read(FILE_NAME), CONTENTS);
    }

    #[test]
    fn test_same_file_from_hard_link_of_symlink_to_symlink_with_option_symlink() {
        let scene = TestScenario::new(util_name!());
        let at = &scene.fixtures;
        let hardlink_to_symlink = "hlsl";
        at.write(FILE_NAME, CONTENTS);
        at.symlink_file(FILE_NAME, SYMLINK_NAME);
        at.hard_link(SYMLINK_NAME, hardlink_to_symlink);
        scene
            .ucmd()
            .args(&["-s", hardlink_to_symlink, SYMLINK_NAME])
            .fails()
            // gvnix: GNU's message, measured (see the note above).
            .stderr_contains("cannot create symbolic link 'symlink' to 'hlsl': File exists");
        assert!(at.file_exists(FILE_NAME));
        assert!(at.symlink_exists(SYMLINK_NAME));
        assert!(at.symlink_exists(hardlink_to_symlink));
        assert_eq!(FILE_NAME, at.resolve_link(SYMLINK_NAME));
        assert_eq!(FILE_NAME, at.resolve_link(hardlink_to_symlink));
        assert_eq!(at.read(FILE_NAME), CONTENTS);
    }

    #[test]
    fn test_same_file_from_hard_link_of_symlink_to_symlink_with_option_symlink_and_force() {
        let scene = TestScenario::new(util_name!());
        let at = &scene.fixtures;
        let hardlink_to_symlink = "hlsl";
        at.write(FILE_NAME, CONTENTS);
        at.symlink_file(FILE_NAME, SYMLINK_NAME);
        at.hard_link(SYMLINK_NAME, hardlink_to_symlink);
        scene
            .ucmd()
            .args(&["-sf", hardlink_to_symlink, SYMLINK_NAME])
            .succeeds();
        assert!(at.file_exists(FILE_NAME));
        assert!(at.symlink_exists(SYMLINK_NAME));
        assert!(at.symlink_exists(hardlink_to_symlink));
        assert_eq!(hardlink_to_symlink, at.resolve_link(SYMLINK_NAME));
        assert_eq!(FILE_NAME, at.resolve_link(hardlink_to_symlink));
        assert_eq!(at.read(FILE_NAME), CONTENTS);
    }

    #[test]
    fn test_hardlink_of_symlink_to_hardlink_of_same_symlink_with_option_no_deref() {
        let scene = TestScenario::new(util_name!());
        let at = &scene.fixtures;
        let hardlink1 = "hardlink_to_symlink_1";
        let hardlink2 = "hardlink_to_symlink_2";
        at.write(FILE_NAME, CONTENTS);
        at.symlink_file(FILE_NAME, SYMLINK_NAME);
        at.hard_link(SYMLINK_NAME, hardlink1);
        at.hard_link(SYMLINK_NAME, hardlink2);
        let ino = at.symlink_metadata(hardlink1).ino();
        assert_eq!(ino, at.symlink_metadata(hardlink2).ino()); // Sanity check
        scene.ucmd().args(&["-P", hardlink1, hardlink2]).succeeds();
        assert!(at.file_exists(FILE_NAME));
        assert!(at.symlink_exists(SYMLINK_NAME));
        // If hardlink a and b point to the same symlink, then cp a b doesn't create a new file
        assert_eq!(ino, at.symlink_metadata(hardlink1).ino());
        assert_eq!(ino, at.symlink_metadata(hardlink2).ino());
    }
}

// the following tests are for how the cp should behave when the source is a symlink
// and link option is given
#[cfg(all(unix, not(target_os = "android")))]
mod link_deref {

    use gvnix_test::util::{AtPath, TestScenario};
    use gvnix_test::util_name;
    use std::os::unix::fs::MetadataExt;

    const FILE: &str = "file";
    const FILE_LINK: &str = "file_link";
    const DIR: &str = "dir";
    const DIR_LINK: &str = "dir_link";
    const DANG_LINK: &str = "dang_link";
    const DST: &str = "dst";

    fn setup_link_deref_tests(source: &str, at: &AtPath) {
        match source {
            FILE_LINK => {
                at.touch(FILE);
                at.symlink_file(FILE, FILE_LINK);
            }
            DIR_LINK => {
                at.mkdir(DIR);
                at.symlink_dir(DIR, DIR_LINK);
            }
            DANG_LINK => at.symlink_file("nowhere", DANG_LINK),
            _ => {}
        }
    }

    // cp --link shouldn't deref source if -P is given
    #[test]
    fn test_cp_symlink_as_source_with_link_and_no_deref() {
        for src in [FILE_LINK, DIR_LINK, DANG_LINK] {
            for r in [false, true] {
                let scene = TestScenario::new(util_name!());
                let at = &scene.fixtures;
                setup_link_deref_tests(src, at);
                let mut args = vec!["--link", "-P", src, DST];
                if r {
                    args.push("-R");
                }
                scene.ucmd().args(&args).succeeds().no_stderr();
                at.is_symlink(DST);
                let src_ino = at.symlink_metadata(src).ino();
                let dest_ino = at.symlink_metadata(DST).ino();
                assert_eq!(src_ino, dest_ino);
            }
        }
    }

    // Dereferencing should fail for dangling symlink.
    #[test]
    fn test_cp_dang_link_as_source_with_link() {
        for option in ["", "-L", "-H"] {
            for r in [false, true] {
                let scene = TestScenario::new(util_name!());
                let at = &scene.fixtures;
                setup_link_deref_tests(DANG_LINK, at);
                let mut args = vec!["--link", DANG_LINK, DST];
                if r {
                    args.push("-R");
                }
                if !option.is_empty() {
                    args.push(option);
                }
                scene
                    .ucmd()
                    .args(&args)
                    .fails()
                    .stderr_contains("No such file or directory");
            }
        }
    }

    // Dereferencing should fail for the 'dir_link' without -R.
    #[test]
    fn test_cp_dir_link_as_source_with_link() {
        for option in ["", "-L", "-H"] {
            let scene = TestScenario::new(util_name!());
            let at = &scene.fixtures;
            setup_link_deref_tests(DIR_LINK, at);
            let mut args = vec!["--link", DIR_LINK, DST];
            if !option.is_empty() {
                args.push(option);
            }
            scene
                .ucmd()
                .args(&args)
                .fails()
                .stderr_contains("cp: -r not specified; omitting directory");
        }
    }

    // cp --link -R 'dir_link' should create a new directory.
    #[test]
    fn test_cp_dir_link_as_source_with_link_and_r() {
        for option in ["", "-L", "-H"] {
            let scene = TestScenario::new(util_name!());
            let at = &scene.fixtures;
            setup_link_deref_tests(DIR_LINK, at);
            let mut args = vec!["--link", "-R", DIR_LINK, DST];
            if !option.is_empty() {
                args.push(option);
            }
            scene.ucmd().args(&args).succeeds();
            at.dir_exists(DST);
        }
    }

    //cp --link 'file_link' should create a hard link to the target.
    #[test]
    fn test_cp_file_link_as_source_with_link() {
        for option in ["", "-L", "-H"] {
            for r in [false, true] {
                let scene = TestScenario::new(util_name!());
                let at = &scene.fixtures;
                setup_link_deref_tests(FILE_LINK, at);
                let mut args = vec!["--link", "-R", FILE_LINK, DST];
                if !option.is_empty() {
                    args.push(option);
                }
                if r {
                    args.push("-R");
                }
                scene.ucmd().args(&args).succeeds();
                at.file_exists(DST);
                let src_ino = at.symlink_metadata(FILE).ino();
                let dest_ino = at.symlink_metadata(DST).ino();
                assert_eq!(src_ino, dest_ino);
            }
        }
    }
}

// The cp command might create directories with excessively permissive permissions temporarily,
// which could be problematic if we aim to preserve ownership or mode. For example, when
// copying a directory, the destination directory could temporarily be setgid on some filesystems.
// This temporary setgid status could grant access to other users who share the same group
// ownership as the newly created directory. To mitigate this issue, when creating a directory we
// disable these excessive permissions.
#[test]
// when -d and -a are overridden with --preserve or --no-preserve make sure that it only
// overrides attributes not other flags like -r or --no_deref implied in -a and -d.
fn test_preserve_attrs_overriding_1() {
    const FILE: &str = "file";
    const SYMLINK: &str = "symlink";
    const DEST: &str = "dest";
    for f in ["-d", "-a"] {
        let scene = TestScenario::new(util_name!());
        let at = &scene.fixtures;
        at.make_file(FILE);
        at.symlink_file(FILE, SYMLINK);
        scene
            .ucmd()
            .args(&[f, "--no-preserve=all", SYMLINK, DEST])
            .succeeds();
        at.symlink_exists(DEST);
    }
}

#[test]
fn test_preserve_attrs_overriding_2() {
    const FILE1: &str = "file1";
    const FILE2: &str = "file2";
    const FOLDER: &str = "folder";
    const DEST: &str = "dest";
    for mut args in [
        // All of the following to args should tell cp to preserve mode and
        // timestamp, but not the link.
        vec!["-r", "--preserve=mode,link,timestamp", "--no-preserve=link"],
        vec![
            "-r",
            "--preserve=mode",
            "--preserve=link",
            "--preserve=timestamp",
            "--no-preserve=link",
        ],
        vec![
            "-r",
            "--preserve=mode,link",
            "--no-preserve=link",
            "--preserve=timestamp",
        ],
        vec!["-a", "--no-preserve=link"],
        vec!["-r", "--preserve", "--no-preserve=link"],
    ] {
        let scene = TestScenario::new(util_name!());
        let at = &scene.fixtures;
        at.mkdir(FOLDER);
        at.make_file(&format!("{FOLDER}/{FILE1}"));
        at.set_mode(&format!("{FOLDER}/{FILE1}"), 0o775);
        at.hard_link(&format!("{FOLDER}/{FILE1}"), &format!("{FOLDER}/{FILE2}"));
        args.append(&mut vec![FOLDER, DEST]);
        let src_file1_metadata = at.metadata(&format!("{FOLDER}/{FILE1}"));
        scene.ucmd().args(&args).succeeds();
        at.dir_exists(DEST);
        let dest_file1_metadata = at.metadata(&format!("{DEST}/{FILE1}"));
        let dest_file2_metadata = at.metadata(&format!("{DEST}/{FILE2}"));
        assert_eq!(
            src_file1_metadata.modified().unwrap(),
            dest_file1_metadata.modified().unwrap()
        );
        assert_eq!(src_file1_metadata.mode(), dest_file1_metadata.mode());
        assert_ne!(dest_file1_metadata.ino(), dest_file2_metadata.ino());
    }
}

#[test]
fn test_no_preserve_mode_with_later_preserve() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    at.touch("src");
    at.set_mode("src", 0o755);

    // 1. cp --no-preserve=mode src dst1 -> mode should not have execute bit (default umask strips permissions)
    scene
        .ucmd()
        .args(&["--no-preserve=mode", "src", "dst1"])
        .succeeds();
    let dst1_mode = at.metadata("dst1").mode() & 0o777;
    assert_ne!(dst1_mode & 0o111, 0o111);

    // 2. cp --no-preserve=mode --preserve=timestamps src dst2 -> mode should match dst1 (--no-preserve=mode not forgotten)
    scene
        .ucmd()
        .args(&["--no-preserve=mode", "--preserve=timestamps", "src", "dst2"])
        .succeeds();
    let dst2_mode = at.metadata("dst2").mode() & 0o777;
    assert_eq!(dst1_mode, dst2_mode);

    // 3. cp --no-preserve=all --preserve=timestamps src dst3 -> mode should match dst1
    scene
        .ucmd()
        .args(&["--no-preserve=all", "--preserve=timestamps", "src", "dst3"])
        .succeeds();
    let dst3_mode = at.metadata("dst3").mode() & 0o777;
    assert_eq!(dst1_mode, dst3_mode);

    // 4. cp --preserve=timestamps --no-preserve=mode src dst4 -> mode should match dst1
    scene
        .ucmd()
        .args(&["--preserve=timestamps", "--no-preserve=mode", "src", "dst4"])
        .succeeds();
    let dst4_mode = at.metadata("dst4").mode() & 0o777;
    assert_eq!(dst1_mode, dst4_mode);

    // 5. cp --no-preserve=mode --preserve=mode src dst5 -> mode should be preserved (0o755) because later flag wins
    scene
        .ucmd()
        .args(&["--no-preserve=mode", "--preserve=mode", "src", "dst5"])
        .succeeds();
    let dst5_mode = at.metadata("dst5").mode() & 0o777;
    assert_eq!(dst5_mode, 0o755);
}

/// Test the behavior of preserving permissions when copying through a symlink
#[test]
fn test_cp_symlink_permissions() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    at.touch("a");
    at.set_mode("a", 0o700);
    at.symlink_file("a", "symlink");
    at.mkdir("dest");
    scene
        .ucmd()
        .args(&["--preserve", "symlink", "dest"])
        .succeeds();
    let dest_dir_metadata = at.metadata("dest/symlink");
    let src_dir_metadata = at.metadata("a");
    assert_eq!(
        src_dir_metadata.permissions().mode(),
        dest_dir_metadata.permissions().mode()
    );
}

/// Test the behavior of preserving permissions of parents when copying through a symlink
#[test]
fn test_cp_parents_symlink_permissions_file() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    at.mkdir("a");
    at.touch("a/file");
    at.set_mode("a", 0o700);
    at.symlink_dir("a", "symlink");
    at.mkdir("dest");
    scene
        .ucmd()
        .args(&["--parents", "-a", "symlink/file", "dest"])
        .succeeds();
    let dest_dir_metadata = at.metadata("dest/symlink");
    let src_dir_metadata = at.metadata("a");
    assert_eq!(
        src_dir_metadata.permissions().mode(),
        dest_dir_metadata.permissions().mode()
    );
}

/// A destination subdirectory that is really a symlink must not be descended
/// into: doing so writes the source subtree through the link and out of the
/// destination tree. GNU refuses with "cannot overwrite non-directory ... with
/// directory".
#[test]
fn test_cp_recursive_dest_subdir_symlink_not_followed() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    at.mkdir_all("src/hooks");
    at.write("src/hooks/payload", "PAYLOAD");
    at.mkdir("dst");
    at.mkdir("outside");
    at.symlink_dir("../outside", "dst/hooks");

    scene
        .ucmd()
        .args(&["-a", "src/.", "dst"])
        .fails()
        .stderr_contains("cannot overwrite non-directory");

    assert!(
        !at.file_exists("outside/payload"),
        "cp wrote through the destination symlink and escaped the target tree"
    );
}

/// A symlinked directory named as the *target* is still a legitimate
/// destination -- only entries discovered inside the tree are refused.
#[test]
fn test_cp_recursive_target_dir_symlink_still_allowed() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    at.mkdir_all("srcdir");
    at.write("srcdir/f", "X");
    at.mkdir("real");
    at.symlink_dir("real", "dstlink");

    scene.ucmd().args(&["-r", "srcdir", "dstlink/"]).succeeds();

    assert!(at.file_exists("real/srcdir/f"));
}

/// Test the behavior of preserving permissions of parents when copying through
/// a symlink when source is a dir.
#[test]
fn test_cp_parents_symlink_permissions_dir() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    at.mkdir_all("a/b");
    at.set_mode("a", 0o755); // Set mode for the actual directory
    at.symlink_dir("a", "symlink");
    at.mkdir("dest");
    scene
        .ucmd()
        .args(&["--parents", "-a", "symlink/b", "dest"])
        .succeeds();
    let dest_dir_metadata = at.metadata("dest/symlink");
    let src_dir_metadata = at.metadata("a");
    assert_eq!(
        src_dir_metadata.permissions().mode(),
        dest_dir_metadata.permissions().mode()
    );
}

/// Test the behavior of copying a file to a destination with parents using absolute paths.
#[test]
fn test_cp_parents_absolute_path() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    at.mkdir_all("a/b");
    at.touch("a/b/f");
    at.mkdir("dest");
    let src = format!("{}/a/b/f", at.root_dir_resolved());
    scene
        .ucmd()
        .args(&["--parents", src.as_str(), "dest"])
        .succeeds();
    let res = format!("dest{}/a/b/f", at.root_dir_resolved());
    at.file_exists(res);
}

#[test]
fn test_copy_symlink_overwrite() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.mkdir("a");
    at.mkdir("b");
    at.mkdir("c");

    at.write("t", "hello");
    at.relative_symlink_file("../t", "a/1");
    at.relative_symlink_file("../t", "b/1");

    ucmd.arg("--no-dereference")
        .arg("a/1")
        .arg("b/1")
        .arg("c")
        .fails()
        .stderr_only(if cfg!(not(windows)) {
            "cp: will not overwrite just-created 'c/1' with 'b/1'\n"
        } else {
            "cp: will not overwrite just-created 'c\\1' with 'b/1'\n"
        });
}

#[test]
fn test_symlink_mode_overwrite() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.mkdir("a");
    at.mkdir("b");

    at.write("a/t", "hello");
    at.write("b/t", "hello");

    if cfg!(not(windows)) {
        ucmd.arg("-s")
            .arg("a/t")
            .arg("b/t")
            .arg(".")
            .fails()
            .stderr_only("cp: will not overwrite just-created './t' with 'b/t'\n");

        assert_eq!(at.read("./t"), "hello");
    } else {
        ucmd.arg("-s")
            .arg("a\\t")
            .arg("b\\t")
            .arg(".")
            .fails()
            .stderr_only("cp: will not overwrite just-created '.\\t' with 'b\\t'\n");

        assert_eq!(at.read(".\\t"), "hello");
    }
}

#[test]
fn test_cp_single_file() {
    let (_at, mut ucmd) = at_and_ucmd!();
    ucmd.arg(TEST_HELLO_WORLD_SOURCE)
        .fails_with_code(1)
        .stderr_contains("missing destination file");
}

#[test]
#[cfg(all(
    unix,
    not(any(target_vendor = "apple", target_os = "android", target_os = "openbsd"))
))]
fn test_cp_preserve_xattr_readonly_source() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    let source_file = "a";
    let dest_file = "e";

    at.touch(source_file);

    let xattr_key = "user.test";
    if !setfattr(xattr_key, "value", &at.plus_as_string(source_file)) {
        println!("test skipped: filesystem rejects xattrs");
        return;
    }

    // Upstream checks its own fixture by running `getfattr` on the source.
    assert!(
        getfattr(xattr_key, &at.plus_as_string(source_file)),
        "Expected '{xattr_key}' not found on the source"
    );

    at.set_readonly(source_file);
    assert!(
        scene
            .fixtures
            .metadata(source_file)
            .permissions()
            .readonly()
    );

    scene
        .ucmd()
        .args(&[
            "--preserve=xattr",
            &at.plus_as_string(source_file),
            &at.plus_as_string(dest_file),
        ])
        .succeeds()
        .no_output();

    assert!(scene.fixtures.metadata(dest_file).permissions().readonly());
    assert!(
        compare_xattrs(&at.plus(source_file), &at.plus(dest_file)),
        "Extended attributes were not preserved"
    );
}

#[test]
fn test_cp_archive_preserves_directory_permissions() {
    // Test for issue #8407
    let (at, mut ucmd) = at_and_ucmd!();

    at.mkdir("test-images");

    let subdirs = ["fail", "gif-test-suite", "randomly-modified", "reftests"];
    let mode = 0o755;

    for (i, subdir) in subdirs.iter().enumerate() {
        let path = format!("test-images/{subdir}");
        at.mkdir(&path);
        at.set_mode(&path, mode);
        at.write(&format!("{path}/test{}.txt", i + 1), "test content");
    }

    ucmd.arg("-a")
        .arg("test-images")
        .arg("test-images-copy")
        .succeeds();

    let check_mode = |path: &str| {
        let metadata = at.metadata(path);
        let mode = metadata.permissions().mode();
        // Check that the permissions are 755 (only checking the last 9 bits)
        assert_eq!(
            mode & 0o777,
            0o755,
            "Directory {path} has incorrect permissions: {:o}",
            mode & 0o777
        );
    };

    for subdir in subdirs {
        check_mode(&format!("test-images-copy/{subdir}"));
    }
}

#[test]
fn test_cp_from_stdin() {
    let (at, mut ucmd) = at_and_ucmd!();
    let target = "target";
    let test_string = "Hello, World!\n";

    ucmd.arg("/dev/fd/0")
        .arg(target)
        .pipe_in(test_string)
        .succeeds();

    assert!(at.file_exists(target));
    assert_eq!(at.read(target), test_string);
}

/// only unix has `/dev/fd/0`
#[test]
fn test_cp_from_stream() {
    let target = "target";
    let test_string1 = "longer: Hello, World!\n";
    let test_string2 = "shorter";
    let scenario = TestScenario::new(util_name!());
    let at = &scenario.fixtures;
    at.touch(target);

    let mut ucmd = scenario.ucmd();
    ucmd.arg("/dev/fd/0")
        .arg(target)
        .pipe_in(test_string1)
        .succeeds();
    assert_eq!(at.read(target), test_string1);

    let mut ucmd = scenario.ucmd();
    ucmd.arg("/dev/fd/0")
        .arg(target)
        .pipe_in(test_string2)
        .succeeds();
    assert_eq!(at.read(target), test_string2);
}

/// only unix has `/dev/fd/0`
#[test]
fn test_cp_from_stream_permission() {
    let target = "target";
    let link = "link";
    let test_string = "Hello, World!\n";
    let (at, mut ucmd) = at_and_ucmd!();

    at.touch(target);
    at.symlink_file(target, link);
    let mode = 0o777;
    at.set_mode("target", mode);

    ucmd.arg("/dev/fd/0")
        .arg(link)
        .pipe_in(test_string)
        .succeeds();

    assert_eq!(at.read(target), test_string);
    assert_eq!(at.metadata(target).permissions().mode(), 0o100_777);
}

// Regression test for https://github.com/uutils/coreutils/issues/9105.
// Absolute operands must not require resolving the current working directory.
#[test]
fn test_cp_absolute_paths_from_deleted_cwd() {
    // gvnix: upstream runs this as an `rstest` case list; the same 2
    // values, unrolled (no `rstest` dependency, card §11).
    for target_exists in [true, false] {
        use std::process::Command;

        let ts = TestScenario::new(util_name!());
        let at = &ts.fixtures;
        at.mkdir_all("src/sub");
        at.write("src/sub/file", "contents");
        at.mkdir("deleted-cwd");
        if target_exists {
            at.mkdir("dst");
        }

        let source = at.plus("src");
        let target = at.plus("dst");
        let deleted_cwd = at.plus("deleted-cwd");
        let output = Command::new("sh")
        .arg("-c")
        .arg("cd \"$1\" && rmdir \"$1\" && exec \"$2\" \"$3\" -Ra --no-preserve=ownership \"$4\" \"$5\"")
        .arg("sh")
        .arg(&deleted_cwd)
        .arg(&ts.bin_path)
        .arg(&ts.util_name)
        .arg(&source)
        .arg(&target)
        .output()
        .unwrap();

        assert!(
            output.status.success(),
            "cp failed from a deleted cwd: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let copied_file = if target_exists {
            target.join("src/sub/file")
        } else {
            target.join("sub/file")
        };
        assert_eq!(std::fs::read_to_string(copied_file).unwrap(), "contents");
    }
}

// Test copying current directory (.) to an existing directory.
// This tests the special case where we copy the current directory
// to an existing directory, ensuring the directory name is properly
// stripped from the descendant path.
#[test]
fn test_cp_current_directory_to_existing_directory() {
    let (at, mut ucmd) = at_and_ucmd!();

    // Create source directory with files
    at.mkdir("source_dir");
    at.touch("source_dir/file1.txt");
    at.touch("source_dir/file2.txt");
    at.mkdir("source_dir/subdir");
    at.touch("source_dir/subdir/file3.txt");

    // Create existing destination directory
    at.mkdir("dest_dir");

    // Copy current directory (.) to existing directory
    // This should copy the contents of source_dir to dest_dir
    ucmd.current_dir(at.plus("source_dir"))
        .args(&["-r", ".", "../dest_dir"])
        .succeeds();

    // Verify files were copied correctly
    assert!(at.file_exists("dest_dir/file1.txt"));
    assert!(at.file_exists("dest_dir/file2.txt"));
    assert!(at.dir_exists("dest_dir/subdir"));
    assert!(at.file_exists("dest_dir/subdir/file3.txt"));

    // Verify the directory structure is correct (no extra nesting)
    assert!(!at.file_exists("dest_dir/source_dir/file1.txt"));
}

// Test copying current directory (.) to a new directory.
// This should create the new directory and copy contents.
#[test]
fn test_cp_current_directory_to_new_directory() {
    let (at, mut ucmd) = at_and_ucmd!();

    // Create source directory with files
    at.mkdir("source_dir");
    at.touch("source_dir/file1.txt");
    at.touch("source_dir/file2.txt");
    at.mkdir("source_dir/subdir");
    at.touch("source_dir/subdir/file3.txt");

    // Copy current directory (.) to new directory
    ucmd.current_dir(at.plus("source_dir"))
        .args(&["-r", ".", "../new_dest_dir"])
        .succeeds();

    // Verify the new directory was created
    assert!(at.dir_exists("new_dest_dir"));

    // Verify files were copied correctly
    assert!(at.file_exists("new_dest_dir/file1.txt"));
    assert!(at.file_exists("new_dest_dir/file2.txt"));
    assert!(at.dir_exists("new_dest_dir/subdir"));
    assert!(at.file_exists("new_dest_dir/subdir/file3.txt"));
}

// Regression test for Launchpad #2167118:
// When copying current directory (.), files or directories inside it that share
// the same name as the current directory itself must not be stripped to empty paths.
#[test]
fn test_cp_current_directory_with_entry_matching_parent_basename() {
    let (at, mut ucmd) = at_and_ucmd!();

    at.mkdir("demo");
    at.touch("demo/file");
    at.touch("demo/demo"); // file has the same name as parent directory

    // Copy current directory (.) to a new directory (reproducer from LP #2167118)
    ucmd.current_dir(at.plus("demo"))
        .args(&["-R", ".", "../out"])
        .succeeds();

    assert!(at.file_exists("out/file"));
    assert!(at.file_exists("out/demo"));

    // Also test copying to an already existing destination directory
    at.mkdir("existing_out");
    let mut ucmd2 = gvnix_test::new_ucmd!();
    ucmd2
        .current_dir(at.plus("demo"))
        .args(&["-R", ".", "../existing_out"])
        .succeeds();

    assert!(at.file_exists("existing_out/file"));
    assert!(at.file_exists("existing_out/demo"));
}

// Test copying current directory (.) with verbose output.
// This ensures the verbose output shows the correct paths.
#[test]
fn test_cp_current_directory_verbose() {
    let (at, mut ucmd) = at_and_ucmd!();

    // Create source directory with files
    at.mkdir("source_dir");
    at.touch("source_dir/file1.txt");
    at.touch("source_dir/file2.txt");

    // Create existing destination directory
    at.mkdir("dest_dir");

    // Copy current directory (.) to existing directory with verbose output
    let result = ucmd
        .current_dir(at.plus("source_dir"))
        .args(&["-rv", ".", "../dest_dir"])
        .succeeds();

    // Verify files were copied
    assert!(at.file_exists("dest_dir/file1.txt"));
    assert!(at.file_exists("dest_dir/file2.txt"));

    // Check that verbose output shows correct paths
    let output = result.stdout_str();
    // The verbose output should show the files being copied
    // The exact path format may vary, so we check for the file names
    assert!(output.contains("file1.txt"));
    assert!(output.contains("file2.txt"));
    // Also check that the destination directory is mentioned
    assert!(output.contains("dest_dir"));
}

// Test copying current directory (.) with preserve attributes.
// This ensures attributes are preserved when copying the current directory.
#[test]
fn test_cp_current_directory_preserve_attributes() {
    use std::os::unix::prelude::MetadataExt;

    let (at, mut ucmd) = at_and_ucmd!();

    // Create source directory with files
    at.mkdir("source_dir");
    at.touch("source_dir/file1.txt");
    at.touch("source_dir/file2.txt");

    // Set specific permissions on the source files
    at.set_mode("source_dir/file1.txt", 0o644);
    at.set_mode("source_dir/file2.txt", 0o755);

    // Set specific timestamps on the source files (1 hour ago)
    let previous = std::time::SystemTime::now() - Duration::from_secs(3600);
    let file1 = std::fs::OpenOptions::new()
        .write(true)
        .open(at.plus("source_dir/file1.txt"))
        .unwrap();
    file1
        .set_times(
            std::fs::FileTimes::new()
                .set_accessed(previous)
                .set_modified(previous),
        )
        .unwrap();
    let file2 = std::fs::OpenOptions::new()
        .write(true)
        .open(at.plus("source_dir/file2.txt"))
        .unwrap();
    file2
        .set_times(
            std::fs::FileTimes::new()
                .set_accessed(previous)
                .set_modified(previous),
        )
        .unwrap();

    // Create existing destination directory
    at.mkdir("dest_dir");

    // Copy current directory (.) with preserve attributes
    ucmd.current_dir(at.plus("source_dir"))
        .args(&["-rp", ".", "../dest_dir"])
        .succeeds();

    // Verify files were copied
    assert!(at.file_exists("dest_dir/file1.txt"));
    assert!(at.file_exists("dest_dir/file2.txt"));

    // Verify that permissions are preserved
    let src_metadata1 = at.metadata("source_dir/file1.txt");
    let dst_metadata1 = at.metadata("dest_dir/file1.txt");
    assert_eq!(
        src_metadata1.mode() & 0o7777,
        dst_metadata1.mode() & 0o7777,
        "file1.txt permissions not preserved"
    );

    let src_metadata2 = at.metadata("source_dir/file2.txt");
    let dst_metadata2 = at.metadata("dest_dir/file2.txt");
    assert_eq!(
        src_metadata2.mode() & 0o7777,
        dst_metadata2.mode() & 0o7777,
        "file2.txt permissions not preserved"
    );

    // Verify that timestamps are preserved
    let src_modified1 = src_metadata1.modified().unwrap();
    let dst_modified1 = dst_metadata1.modified().unwrap();
    assert_eq!(
        src_modified1, dst_modified1,
        "file1.txt timestamps not preserved"
    );

    let src_modified2 = src_metadata2.modified().unwrap();
    let dst_modified2 = dst_metadata2.modified().unwrap();
    assert_eq!(
        src_modified2, dst_modified2,
        "file2.txt timestamps not preserved"
    );
}

// Test that copying current directory (.) to itself is disallowed.
// This should fail with an appropriate error message.
#[test]
fn test_cp_current_directory_to_itself_disallowed() {
    let (at, mut ucmd) = at_and_ucmd!();

    // Create a directory
    at.mkdir("test_dir");
    at.touch("test_dir/file1.txt");

    // Try to copy current directory (.) to itself
    // gvnix: measured against the reference — `cp -r . .` is the same-file pair
    // (`cp: '.' and './.' are the same file`); the "cannot copy a directory … into
    // itself" text belongs to `cp -r d d`, pinned by the next test.
    ucmd.current_dir(at.plus("test_dir"))
        .args(&["-r", ".", "."])
        .fails()
        .stderr_contains("are the same file");
}

// Test copying current directory (.) with symlinks.
// This ensures symlinks are handled correctly when copying the current directory.
#[test]
fn test_cp_current_directory_with_symlinks() {
    let (at, mut ucmd) = at_and_ucmd!();

    // Create source directory with files and symlinks
    at.mkdir("source_dir");
    at.touch("source_dir/file1.txt");
    at.symlink_file("file1.txt", "source_dir/link1.txt");
    at.mkdir("source_dir/subdir");
    at.touch("source_dir/subdir/file2.txt");
    at.symlink_file("../file1.txt", "source_dir/subdir/link2.txt");

    // Create existing destination directory
    at.mkdir("dest_dir");

    // Copy current directory (.) to existing directory
    ucmd.current_dir(at.plus("source_dir"))
        .args(&["-r", ".", "../dest_dir"])
        .succeeds();

    // Verify files and symlinks were copied correctly
    assert!(at.file_exists("dest_dir/file1.txt"));
    assert!(at.is_symlink("dest_dir/link1.txt"));
    assert!(at.dir_exists("dest_dir/subdir"));
    assert!(at.file_exists("dest_dir/subdir/file2.txt"));
    assert!(at.is_symlink("dest_dir/subdir/link2.txt"));
}

#[test]
fn test_cp_no_dereference_symlink_with_parents() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    at.mkdir("directory");
    at.symlink_file("directory", "symlink-to-directory");

    ts.ucmd()
        .args(&["--parents", "--no-dereference", "symlink-to-directory", "x"])
        .fails()
        .stderr_contains("with --parents, the destination must be a directory");

    at.mkdir("x");
    ts.ucmd()
        .args(&["--parents", "--no-dereference", "symlink-to-directory", "x"])
        .succeeds();
    assert_eq!(at.resolve_link("x/symlink-to-directory"), "directory");
}

#[test]
fn test_cp_recursive_no_dereference_symlink_to_directory() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.mkdir("source_dir");
    at.touch("source_dir/file.txt");
    at.symlink_file("source_dir", "symlink_to_dir");

    // Copy with -r --no-dereference (or -rP): should copy the symlink, not the directory contents
    ts.ucmd()
        .args(&["-r", "--no-dereference", "symlink_to_dir", "dest"])
        .succeeds();

    assert!(at.is_symlink("dest"));
    assert_eq!(at.resolve_link("dest"), "source_dir");
}

#[test]
fn test_cp_recursive_files_ending_in_backslash() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    at.mkdir("a");
    at.touch("a/foo\\");
    ts.ucmd().args(&["-r", "a", "b"]).succeeds();
    assert!(at.file_exists("b/foo\\"));
}

#[test]
fn test_cp_no_preserve_target_directory() {
    /* Expected result:
    ├── a
    │   └── b
    │       └── c
    │           └── d
    │               └── f1
    ├── d
    │   └── f1
    └── e
        ├── b
        │   └── c
        │       └── d
        │           ├── c
        │           │   └── d
        │           │       └── f1
        │           └── f1
        ├── d
        │   └── f1
        ├── f2
        └── f3
     */

    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    at.mkdir_all("a/b/c/d");
    at.touch("a/b/c/d/f1");
    ts.ucmd().args(&["-rT", "a", "e"]).succeeds();
    at.touch("e/f2");
    ts.ucmd().args(&["-rT", "a/", "e/"]).succeeds();
    at.touch("e/f3");
    ts.ucmd().args(&["-rvT", "a/b/c", "e/"]).succeeds();
    ts.ucmd().args(&["-rvT", "a/b/", "e/b/c/d/"]).succeeds();
    ts.ucmd().args(&["-rT", "a/b/c", "."]).succeeds();
    assert!(!at.dir_exists("e/a"));
    assert!(at.file_exists("e/b/c/d/f1"));
    assert!(at.file_exists("e/b/c/d/c/d/f1"));
    assert!(!at.dir_exists("e/c"));
    assert!(!at.dir_exists("e/c/d/b"));
    assert!(at.file_exists("e/d/f1"));
    assert!(at.file_exists("./d/f1"));
    assert!(at.file_exists("e/f2"));
    assert!(at.file_exists("e/f3"));
}

#[test]
fn test_cp_recurse_verbose_output() {
    let source_dir = "source_dir";
    let target_dir = "target_dir";
    let file = "file";
    // gvnix: no trailing separator: the destination of a top-level directory copy is the
    // name under the (here absent) target, which is what `emit_verbose` prints (copy.c:2991
    // — measured: `cp -v -r s t2` prints `'s' -> 't2'`, then the contents). The
    // window spelling differs only in the separator, so one expectation is right on
    // either platform.
    let output = format!(
        "'{source_dir}' -> '{target_dir}'\n'{source_dir}/{file}' -> '{target_dir}/{file}'\n"
    );
    let (at, mut ucmd) = at_and_ucmd!();

    at.mkdir(source_dir);
    at.touch(format!("{source_dir}/{file}"));

    ucmd.arg(source_dir)
        .arg(target_dir)
        .arg("-r")
        .arg("--verbose")
        .succeeds()
        .no_stderr()
        .stdout_is(output);
}

#[test]
fn test_cp_recurse_verbose_output_with_symlink() {
    let source_dir = "source_dir";
    let target_dir = "target_dir";
    let file = "file";
    let symlink = "symlink";
    // gvnix: the pair line for the directory itself has no trailing separator (copy.c:2991
    // `emit_verbose`; measured: `cp -v -r s t2` prints `'s' -> 't2'`, then the contents),
    // and the link is copied as a link — one expectation, the same on either platform
    // except for the separator inside the names.
    let output = format!(
        "'{source_dir}' -> '{target_dir}'\n'{source_dir}/{symlink}' -> '{target_dir}/{symlink}'\n"
    );
    let (at, mut ucmd) = at_and_ucmd!();

    at.mkdir(source_dir);
    at.touch(file);
    at.symlink_file(file, format!("{source_dir}/{symlink}").as_str());

    ucmd.arg(source_dir)
        .arg(target_dir)
        .arg("-r")
        .arg("--verbose")
        .succeeds()
        .no_stderr()
        .stdout_is(output);
}

#[test]
fn test_cp_recurse_verbose_output_with_symlink_already_exists() {
    let source_dir = "source_dir";
    let target_dir = "target_dir";
    let file = "file";
    let symlink = "symlink";
    #[cfg(not(windows))]
    let output = format!(
        "removed '{target_dir}/{symlink}'\n'{source_dir}/{symlink}' -> '{target_dir}/{symlink}'\n"
    );
    #[cfg(windows)]
    let output = format!(
        "removed '{target_dir}\\{symlink}'\n'{source_dir}\\{symlink}' -> '{target_dir}\\{symlink}'\n"
    );
    let (at, mut ucmd) = at_and_ucmd!();

    at.mkdir(source_dir);
    at.touch(file);
    at.symlink_file(file, format!("{source_dir}/{symlink}").as_str());
    at.mkdir(target_dir);
    at.symlink_file(file, format!("{target_dir}/{symlink}").as_str());

    ucmd.arg(source_dir)
        .arg(target_dir)
        .arg("-r")
        .arg("--verbose")
        .arg("-T")
        .succeeds()
        .no_stderr()
        .stdout_is(output);
}

#[test]
fn test_cp_hlp_flag_ordering() {
    // GNU cp: "If more than one of -H, -L, and -P is specified, only the final one takes effect"
    let (at, mut ucmd) = at_and_ucmd!();
    at.touch("file.txt");
    at.symlink_file("file.txt", "symlink");

    // -HP: P wins, copy symlink as symlink
    ucmd.args(&["-HP", "symlink", "dest_hp"]).succeeds();
    assert!(at.is_symlink("dest_hp"));

    // -PH: H wins, copy target file
    let (at, mut ucmd) = at_and_ucmd!();
    at.touch("file.txt");
    at.symlink_file("file.txt", "symlink");
    ucmd.args(&["-PH", "symlink", "dest_ph"]).succeeds();
    assert!(!at.is_symlink("dest_ph"));
    assert!(at.file_exists("dest_ph"));
}

#[test]
fn test_cp_archive_deref_flag_ordering() {
    // (flags, expect_symlink): last flag wins; a/d imply -P, H/L dereference
    for (flags, expect_symlink) in [
        ("-Ha", true),
        ("-aH", false),
        ("-Hd", true),
        ("-dH", false),
        ("-La", true),
        ("-aL", false),
        ("-Ld", true),
        ("-dL", false),
    ] {
        let (at, mut ucmd) = at_and_ucmd!();
        at.touch("file.txt");
        at.symlink_file("file.txt", "symlink");
        let dest = format!("dest{flags}");
        ucmd.args(&[flags, "symlink", &dest]).succeeds();
        assert_eq!(at.is_symlink(&dest), expect_symlink, "failed for {flags}");
    }
}

/// Regression test: -a keeps recursion when combined with -L/-H/-d.
/// https://github.com/uutils/coreutils/issues/13207
#[test]
fn test_cp_archive_deref_preserves_recursive() {
    for flags in ["-afL", "-aLf", "-aHL", "-adL"] {
        let (at, mut ucmd) = at_and_ucmd!();
        at.mkdir("srcdir");
        at.touch("srcdir/file.txt");
        let dest = format!("dest_{}", flags.replace('-', ""));
        ucmd.args(&[flags, "srcdir", &dest]).succeeds();
        assert!(
            at.file_exists(format!("{dest}/file.txt")),
            "failed for {flags}: destination file missing"
        );
    }
}

/// -aL should preserve file permissions (--preserve=all from -a).
#[test]
fn test_cp_archive_deref_preserves_mode() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.mkdir("srcdir");
    at.touch("srcdir/file.txt");
    at.set_mode("srcdir/file.txt", 0o705);
    ucmd.args(&["-aL", "srcdir", "dest"]).succeeds();
    let mode = at.metadata("dest/file.txt").permissions().mode();
    assert_eq!(
        mode & 0o777,
        0o705,
        "-aL should preserve mode, got 0o{mode:o}"
    );
}

/// -dL should preserve hardlinks (--preserve=links from -d survives -L override).
#[test]
fn test_cp_no_deref_preserve_with_deref_keeps_hardlinks() {
    use std::os::linux::fs::MetadataExt;
    let (at, mut ucmd) = at_and_ucmd!();
    at.touch("file1");
    at.hard_link("file1", "file2");
    at.mkdir("target_dir");
    ucmd.args(&["-dL", "file1", "file2", "target_dir"])
        .succeeds();
    // -dL: hardlink preserved → target_dir/file1 should have nlink == 2
    // (both file1 and file2 point to the same inode in target_dir)
    let nlink = at.metadata("target_dir/file1").st_nlink();
    assert_eq!(
        nlink, 2,
        "-dL should preserve hardlinks (expected nlink=2, got nlink={nlink})"
    );
}

/// -aL inside a directory: inner symlinks should be dereferenced,
/// while -a preserves them (last-flag-wins for dereference).
#[test]
fn test_cp_archive_deref_symlinks_inside_dir() {
    use std::os::unix::fs::symlink;
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    at.mkdir("srcdir");
    at.touch("srcdir/real.txt");
    symlink("real.txt", at.plus_as_string("srcdir/link.txt")).unwrap();

    // -a (no deref): inner symlinks preserved
    scene.ucmd().args(&["-a", "srcdir", "dest_a"]).succeeds();
    assert!(
        at.is_symlink("dest_a/link.txt"),
        "-a: inner symlink should be preserved"
    );

    // -aL (last is -L, deref): inner symlinks dereferenced
    scene.ucmd().args(&["-aL", "srcdir", "dest_aL"]).succeeds();
    assert!(
        !at.is_symlink("dest_aL/link.txt"),
        "-aL: inner symlink should be dereferenced"
    );

    // -La (last is -a, no deref): inner symlinks preserved
    scene.ucmd().args(&["-La", "srcdir", "dest_La"]).succeeds();
    assert!(
        at.is_symlink("dest_La/link.txt"),
        "-La: inner symlink should be preserved"
    );
}

/// -aH: inner symlinks preserved (a wins for recursive), CLI symlinks followed (H wins for CLI).
#[test]
fn test_cp_archive_cli_deref_inner_preserved() {
    use std::os::unix::fs::symlink;
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    at.mkdir("srcdir");
    at.touch("srcdir/real.txt");
    symlink("real.txt", at.plus_as_string("srcdir/link.txt")).unwrap();

    // -aH: CLI symlink dereferenced, inner symlinks preserved
    scene.ucmd().args(&["-aH", "srcdir", "dest_aH"]).succeeds();
    assert!(
        at.is_symlink("dest_aH/link.txt"),
        "-aH: inner symlink should be preserved (a wins for recursive)"
    );

    // -Ha: CLI + inner symlinks preserved (a wins since last)
    scene.ucmd().args(&["-Ha", "srcdir", "dest_Ha"]).succeeds();
    assert!(
        at.is_symlink("dest_Ha/link.txt"),
        "-Ha: inner symlink should be preserved (a is last)"
    );
}

/// Precedence: repeating the same flag should take the last position.
#[test]
fn test_cp_archive_deref_repeated_flag_last_wins() {
    use std::os::unix::fs::symlink;
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    at.mkdir("srcdir");
    at.touch("srcdir/real.txt");
    symlink("real.txt", at.plus_as_string("srcdir/link.txt")).unwrap();

    // -aL -a: -a is last, inner symlinks preserved
    scene
        .ucmd()
        .args(&["-aL", "-a", "srcdir", "dest"])
        .succeeds();
    assert!(
        at.is_symlink("dest/link.txt"),
        "-aL -a: last -a should preserve inner symlinks"
    );

    // -La -L: -L is last, inner symlinks dereferenced
    scene
        .ucmd()
        .args(&["-La", "-L", "srcdir", "dest2"])
        .succeeds();
    assert!(
        !at.is_symlink("dest2/link.txt"),
        "-La -L: last -L should dereference inner symlinks"
    );
}

#[test]
fn test_cp_circular_symbolic_links_in_directory() {
    let source_dir = "source_dir";
    let target_dir = "target_dir";
    let (at, mut ucmd) = at_and_ucmd!();
    let separator = std::path::MAIN_SEPARATOR_STR;

    at.mkdir(source_dir);
    at.symlink_file(
        format!("{source_dir}/a").as_str(),
        format!("{source_dir}/b").as_str(),
    );
    at.symlink_file(
        format!("{source_dir}/b").as_str(),
        format!("{source_dir}/a").as_str(),
    );

    ucmd.arg(source_dir)
        .arg(target_dir)
        .arg("-rL")
        .fails_with_code(1)
        // gvnix: upstream's own walker error. The reference fails the `stat` of the
        // cyclic link and reports it with the errno (copy.c:463-467 `cannot stat %s`;
        // ELOOP's text is strerror's) — measured: `cp -rL` over a two-link cycle.
        .stderr_contains(format!(
            "cannot stat '{source_dir}{separator}a': Too many levels of symbolic links"
        ))
        .stderr_contains(format!(
            "cannot stat '{source_dir}{separator}b': Too many levels of symbolic links"
        ));
}

/// Test that copying to an existing file maintains its permissions, unix only because .mode() only
/// works on Unix
#[test]
fn test_cp_to_existing_file_permissions() {
    let (at, mut ucmd) = at_and_ucmd!();

    at.touch("src");
    at.touch("dst");

    let src_path = at.plus("src");
    let dst_path = at.plus("dst");

    let mut src_permissions = std::fs::metadata(&src_path).unwrap().permissions();
    src_permissions.set_readonly(true);
    set_permissions(&src_path, src_permissions).unwrap();

    let dst_mode = std::fs::metadata(&dst_path).unwrap().permissions().mode();

    ucmd.args(&["src", "dst"]).succeeds();

    let new_dst_mode = std::fs::metadata(&dst_path).unwrap().permissions().mode();
    assert_eq!(dst_mode, new_dst_mode);
}

#[test]
#[cfg(target_os = "linux")]
fn test_cp_xattr_enotsup_handling() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    at.write("src", "x");

    // Check if setfattr is available and source fs supports xattrs
    if !setfattr("user.t", "v", &at.plus_as_string("src")) {
        return; // Skip: setfattr not available or source doesn't support xattrs
    }

    // Check if /dev/shm exists
    if !Path::new("/dev/shm").exists() {
        return; // Skip: /dev/shm not available
    }

    // Check if /dev/shm actually doesn't support xattrs by trying to set one
    let shm_test_file = "/dev/shm/xattr_test_probe";
    std::fs::write(shm_test_file, "test").ok();
    let shm_supports_xattr = setfattr("user.t", "v", shm_test_file);
    std::fs::remove_file(shm_test_file).ok();

    if shm_supports_xattr {
        return; // Skip: /dev/shm supports xattrs on this system
    }

    // -a: silent success
    scene
        .ucmd()
        .args(&["-a", &at.plus_as_string("src"), "/dev/shm/t1"])
        .succeeds()
        .no_stderr();
    // --preserve=all: silent success
    scene
        .ucmd()
        .args(&["--preserve=all", &at.plus_as_string("src"), "/dev/shm/t2"])
        .succeeds()
        .no_stderr();
    // --preserve=xattr: must fail with proper message
    scene
        .ucmd()
        .args(&["--preserve=xattr", &at.plus_as_string("src"), "/dev/shm/t3"])
        .fails()
        .stderr_contains("setting attributes")
        .stderr_contains("Operation not supported");
    for f in ["/dev/shm/t1", "/dev/shm/t2", "/dev/shm/t3"] {
        std::fs::remove_file(f).ok();
    }
}

/// A failed --preserve=xattr must not empty the already-copied destination;
/// only a failure to preserve the SELinux context empties it.
///
/// `gvnix:` three differences, all of them the machine's. The two `setfattr` probes are the
/// `setxattr` behind the helpers above (the command is not installed here). `CARGO_TARGET_TMPDIR`
/// has no equivalent in this suite, so the destination is the scene's own fixtures directory —
/// the point of the fixture is two *different* file systems, the source's taking a value the
/// destination's refuses, and the fixtures directory is on the build file system exactly as
/// upstream's `target/tmp` is. And the value is not upstream's fixed 9 KiB but the largest one
/// the source's file system takes (12 §2 rule 5): 9 KiB is small for a tmpfs and large for
/// ext4, which is the difference the fixture lives on, and that is a property of the host.
/// Which refusal follows from that is the file system's, and the message asserted below is
/// chosen from it — on the CI host a tmpfs `/dev/shm` holds tens of KiB and the build file
/// system refuses with `ENOSPC`, which is the case upstream wrote; on the host where this gate
/// first ran, `/dev/shm` has no `user_xattr` (measured 2026-11-28) and takes the `ENOTSUP`
/// half instead. Upstream's assertions are otherwise untouched (08 §1.1).
#[test]
#[cfg(target_os = "linux")]
fn test_cp_xattr_failure_keeps_dest_contents() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    // tmpfs accepts large user-xattr values while ext4 and friends cap them
    // near the block size, so copying such a source out of tmpfs makes
    // --preserve=xattr fail only after the file data has been written.
    // The fixtures dir may itself be on tmpfs, so put the destination in
    // the fixtures of this run, which live on the build filesystem.
    let pid = std::process::id();
    let source = format!("/dev/shm/cp_keep_dest_{pid}");
    at.mkdir("keepdest");
    let dest_dir = at.plus_as_string("keepdest");
    if std_fs::write(&source, "kept content").is_err() {
        return; // skip: no usable /dev/shm or fixtures directory
    }
    // The size is asked on a file of its own, so that the source holds only the one
    // attribute the copy is asked to carry: on ext4 a second attribute of the same
    // footprint would be refused for the file's own reason, not the destination's.
    let sizing = format!("/dev/shm/cp_keep_dest_{pid}_size");
    std_fs::write(&sizing, "x").ok();
    let size = largest_xattr_value(&sizing);
    std_fs::remove_file(&sizing).ok();
    let big_value = "y".repeat(size.unwrap_or(0));
    let source_accepts = size.is_some() && setfattr("user.huge", &big_value, &source);
    let probe = format!("{dest_dir}/probe");
    std_fs::write(&probe, "x").unwrap();
    let refused = setfattr_refused("user.huge", &big_value, &probe);
    let errno = match (source_accepts, refused) {
        (true, Some(e)) => e,
        _ => {
            std_fs::remove_file(&source).ok();
            println!("test skipped: these file systems cannot produce the failure");
            return; // skip: this filesystem combination cannot produce the failure
        }
    };
    // Which of the reference's two messages follows is the file system's errno's choice
    // (copy.c:700-703, copy.c:765-796). Both halves were measured in the reference
    // container: a source holding a value the destination will not take with room to spare
    // is the `ENOSPC` one, `setting attribute 'user.huge' for 'user.huge': No space left on
    // device`; a destination that holds no attribute at all is the `ENOTSUP` one,
    // `setting attributes for <destination>`, one line however many the source has. The
    // rest of the test — the data is still in the destination, the mode is still the
    // source's — does not care which it was.
    const ENOTSUP: i32 = 95;
    const ENODATA: i32 = 61;
    let said = match errno {
        ENOTSUP | ENODATA => "setting attributes for",
        _ => "setting attribute 'user.huge' for 'user.huge'",
    };

    let out = format!("{dest_dir}/out");
    scene
        .ucmd()
        .arg("--preserve=xattr")
        .arg(&source)
        .arg(&out)
        .fails()
        .stderr_contains(said);
    assert_eq!(std_fs::read_to_string(&out).unwrap(), "kept content");

    // A read-only source propagates its mode to the destination; the failure
    // handling must neither empty the file nor leave the mode altered.
    set_permissions(&source, std_fs::Permissions::from_mode(0o444)).unwrap();
    let out_ro = format!("{dest_dir}/out_ro");
    scene
        .ucmd()
        .arg("--preserve=xattr")
        .arg(&source)
        .arg(&out_ro)
        .fails()
        .stderr_contains(said);
    assert_eq!(std_fs::read_to_string(&out_ro).unwrap(), "kept content");
    assert_eq!(
        std_fs::metadata(&out_ro).unwrap().mode() & 0o777,
        0o444,
        "destination mode should stay read-only"
    );

    std_fs::remove_file(&source).ok();
    set_permissions(&out_ro, std_fs::Permissions::from_mode(0o644)).ok();
}

#[test]
fn test_cp_preserve_directory_permissions_by_default() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    let dir = "a/b/c/d";
    let file = "foo.txt";

    at.mkdir_all(dir);

    let file_path = format!("{dir}/{file}");

    at.touch(file_path);

    scene.cmd("chmod").arg("-R").arg("555").arg("a").succeeds();
    scene.cmd("cp").arg("-r").arg("a").arg("b").succeeds();

    scene.ucmd().arg("-r").arg("a").arg("c").succeeds();

    // only verify owner bits on Android
    if cfg!(target_os = "android") {
        assert_eq!(at.metadata("b").mode() & 0o700, 0o500);
        assert_eq!(at.metadata("b/b").mode() & 0o700, 0o500);
        assert_eq!(at.metadata("b/b/c").mode() & 0o700, 0o500);
        assert_eq!(at.metadata("b/b/c/d").mode() & 0o700, 0o500);

        assert_eq!(at.metadata("c").mode() & 0o700, 0o500);
        assert_eq!(at.metadata("c/b").mode() & 0o700, 0o500);
        assert_eq!(at.metadata("c/b/c").mode() & 0o700, 0o500);
        assert_eq!(at.metadata("c/b/c/d").mode() & 0o700, 0o500);
    } else {
        assert_eq!(at.metadata("b").mode(), 0o40555);
        assert_eq!(at.metadata("b/b").mode(), 0o40555);
        assert_eq!(at.metadata("b/b/c").mode(), 0o40555);
        assert_eq!(at.metadata("b/b/c/d").mode(), 0o40555);

        assert_eq!(at.metadata("c").mode(), 0o40555);
        assert_eq!(at.metadata("c/b").mode(), 0o40555);
        assert_eq!(at.metadata("c/b/c").mode(), 0o40555);
        assert_eq!(at.metadata("c/b/c/d").mode(), 0o40555);
    }
}

#[test]
fn test_cp_existing_perm_dir() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    scene
        .cmd("mkdir")
        .arg("-p")
        .arg("-m")
        .arg("ug-s,u=rwx,g=rwx,o=rx")
        .arg("src/dir")
        .umask(0o022)
        .succeeds();
    scene
        .cmd("mkdir")
        .arg("-p")
        .arg("-m")
        .arg("ug-s,u=rwx,g=,o=")
        .arg("dst/dir")
        .umask(0o022)
        .succeeds();

    scene.ucmd().arg("-r").arg("src/.").arg("dst/").succeeds();

    let mode = at.metadata("dst/dir").mode();

    assert_eq!(mode, 0o40700);
}

#[test]
fn test_cp_gnu_preserve_mode() {
    use std::io;

    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    scene.cmd("mkdir").arg("d1").succeeds();
    scene.cmd("mkdir").arg("d2").succeeds();
    scene.cmd("chmod").arg("705").arg("d2").succeeds();

    scene
        .ucmd()
        .arg("--no-preserve=mode")
        .arg("-r")
        .arg("d2")
        .arg("d3")
        .set_stdout(io::stdout())
        .succeeds();

    let d1_mode = at.metadata("d1").mode();
    let d3_mode = at.metadata("d3").mode();

    assert_eq!(d1_mode, d3_mode);
}

// Covers the happy path for issue #9750: when chown succeeds (src owner ==
// current user), `cp -p` preserves setuid/setgid. The failure-path behavior —
// stripping setuid/setgid when chown cannot preserve ownership — requires a
// multi-user setup (source owned by a different uid, cp run as non-root) and
// is exercised by GNU's test suite; documenting here as future coverage.
#[test]
fn test_cp_preserve_setuid_when_chown_succeeds() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.touch("src");
    at.set_mode("src", 0o4755);

    ucmd.arg("-p").arg("src").arg("dst").succeeds();

    let mode = at.metadata("dst").mode() & 0o7777;
    assert_eq!(
        mode & 0o4000,
        0o4000,
        "setuid bit should be preserved when chown succeeds (got mode {mode:o})"
    );
}

#[test]
fn test_cp_recursive_non_utf8_source() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
    let (at, mut ucmd) = at_and_ucmd!();

    at.mkdir(OsStr::from_bytes(b"dir\x80"));
    at.mkdir("dir2");
    at.touch(OsStr::from_bytes(b"dir\x80/a"));

    ucmd.arg("-r")
        .arg(OsStr::from_bytes(b"dir\x80/."))
        .arg("dir2")
        .succeeds()
        .no_output();

    assert!(at.plus("dir2").join("a").exists());
}

// Regression guard for issue #10011: cp now creates the destination with
// mode 0o600 instead of the umask-derived 0o666, so another user in a
// shared directory cannot open the file through its permissive initial
// mode before cp applies the final permissions. The final mode must still
// match the source mode masked by the running umask, so no user-visible
// behavior changes.
#[test]
fn test_cp_final_mode_unchanged_after_restrictive_create() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.touch("src");
    at.set_mode("src", 0o644);

    ucmd.umask(0o022).arg("src").arg("dst").succeeds();

    let mode = at.metadata("dst").mode() & 0o777;
    assert_eq!(
        mode, 0o644,
        "dst final mode should match source & ~umask (got {mode:o})"
    );
}

// Sanity check for the `-P` happy path: a symlink source is copied as a
// symlink, not by following it. The actual `O_NOFOLLOW` invariant for
// issue #10017 (path swap to a symlink between lstat and open) cannot be
// raced deterministically from a unit test; that is locked in by the
// strace check in util/check-safe-traversal.sh, which fails if a future
// change drops `O_NOFOLLOW` from the source open under `-P`.
#[test]
fn test_cp_no_dereference_copies_symlink_as_symlink() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.write("target", "secret target contents");
    at.symlink_file("target", "src_link");

    ucmd.arg("-P").arg("src_link").arg("dst").succeeds();
    assert!(at.symlink_exists("dst"));
    assert!(at.read_symlink("dst").ends_with("target"));
}

// Regression for GNU tests/cp/deref-slink: when the destination exists as
// a symlink, `cp -d` (which implies --no-dereference for the source) must
// still follow the destination symlink and overwrite the link's target.
// `-P`/`-d` only forbids dereferencing on the source side; applying
// O_NOFOLLOW to the dest open broke this and surfaced as ELOOP.
#[test]
fn test_cp_d_overwrites_existing_symlink_dest() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.touch("f");
    at.touch("slink-target");
    at.symlink_file("slink-target", "slink");

    ucmd.arg("-d").arg("f").arg("slink").succeeds();

    // The destination symlink itself remains a symlink (GNU follows it
    // through to the target rather than replacing it).
    assert!(at.symlink_exists("slink"));
    assert!(at.read_symlink("slink").ends_with("slink-target"));
}
