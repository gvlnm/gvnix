// upstream: tests/by-util/test_ln.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2), with the upstream function names.
//! Only the `uutests` imports change to `gvnix_test`; the tests whose assertions contradict
//! the pinned GNU are adapted line by line with a `// gvnix:` comment, and the ones that
//! exercise an out-of-scope option (`-i`, `-b`, `-S`, `--backup`) are listed under
//! "Excluded upstream tests" in UPSTREAM.md. Run with `cargo xtask uutils-tests ln`.

use gvnix_test::util::TestScenario;
use gvnix_test::{at_and_ucmd, new_ucmd, util_name};

#[test]
fn test_invalid_arg() {
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}

#[test]
fn test_symlink_existing_file() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "test_symlink_existing_file";
    let link = "test_symlink_existing_file_link";

    at.touch(file);

    ucmd.args(&["-s", file, link]).succeeds().no_stderr();

    assert!(at.file_exists(file));
    assert!(at.is_symlink(link));
    assert_eq!(at.resolve_link(link), file);
}

#[test]
fn test_symlink_dangling_file() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "test_symlink_dangling_file";
    let link = "test_symlink_dangling_file_link";

    ucmd.args(&["-s", file, link]).succeeds().no_stderr();
    assert!(!at.file_exists(file));
    assert!(at.is_symlink(link));
    assert_eq!(at.resolve_link(link), file);
}

#[test]
fn test_symlink_existing_directory() {
    let (at, mut ucmd) = at_and_ucmd!();
    let dir = "test_symlink_existing_dir";
    let link = "test_symlink_existing_dir_link";

    at.mkdir(dir);

    ucmd.args(&["-s", dir, link]).succeeds().no_stderr();
    assert!(at.dir_exists(dir));
    assert!(at.is_symlink(link));
    assert_eq!(at.resolve_link(link), dir);
}

#[test]
fn test_symlink_dangling_directory() {
    let (at, mut ucmd) = at_and_ucmd!();
    let dir = "test_symlink_dangling_dir";
    let link = "test_symlink_dangling_dir_link";

    ucmd.args(&["-s", dir, link]).succeeds().no_stderr();
    assert!(!at.dir_exists(dir));
    assert!(at.is_symlink(link));
    assert_eq!(at.resolve_link(link), dir);
}

#[test]
fn test_symlink_circular() {
    let (at, mut ucmd) = at_and_ucmd!();
    let link = "test_symlink_circular";

    ucmd.args(&["-s", link]).succeeds().no_stderr();
    assert!(at.is_symlink(link));
    assert_eq!(at.resolve_link(link), link);
}

#[test]
fn test_symlink_do_not_overwrite() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "test_symlink_do_not_overwrite";
    let link = "test_symlink_do_not_overwrite_link";

    at.touch(file);
    at.touch(link);

    ucmd.args(&["-s", file, link]).fails();
    assert!(at.file_exists(file));
    assert!(at.file_exists(link));
    assert!(!at.is_symlink(link));
}

#[test]
fn test_symlink_overwrite_force() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file_a = "test_symlink_overwrite_force_a";
    let file_b = "test_symlink_overwrite_force_b";
    let link = "test_symlink_overwrite_force_link";

    // Create symlink
    at.symlink_file(file_a, link);
    assert!(at.is_symlink(link));
    assert_eq!(at.resolve_link(link), file_a);

    // Force overwrite of existing symlink
    ucmd.args(&["--force", "-s", file_b, link]).succeeds();
    assert!(at.is_symlink(link));
    assert_eq!(at.resolve_link(link), file_b);
}

/// A forced replace must be atomic, so a concurrent creator always loses.
/// Fails reliably if unlink-then-create ever comes back.
#[test]
// Android's app-private filesystem refuses hard links.
#[cfg(all(unix, not(any(target_os = "redox", target_os = "android"))))]
fn test_force_replace_never_leaves_the_destination_name_free() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    for symbolic in [true, false] {
        let scene = TestScenario::new(util_name!());
        let at = &scene.fixtures;
        at.touch("a");
        at.touch("b");
        if symbolic {
            at.symlink_file("a", "link");
        } else {
            at.hard_link("a", "link");
        }

        let target = at.plus("link");
        let stop = Arc::new(AtomicBool::new(false));
        let claimed = Arc::new(AtomicBool::new(false));

        let (racer_stop, racer_claimed) = (stop.clone(), claimed.clone());
        let racer = std::thread::spawn(move || {
            while !racer_stop.load(Ordering::Relaxed) {
                // Succeeds only if the name is unoccupied at this instant.
                if std::os::unix::fs::symlink("claimed-by-attacker", &target).is_ok() {
                    racer_claimed.store(true, Ordering::Relaxed);
                    return;
                }
            }
        });

        for _ in 0..100 {
            let mut args = vec!["--force"];
            if symbolic {
                args.push("-s");
            }
            args.extend_from_slice(&["b", "link"]);
            scene.ucmd().args(&args).succeeds();
        }

        stop.store(true, Ordering::Relaxed);
        racer.join().unwrap();

        assert!(
            !claimed.load(Ordering::Relaxed),
            "destination name was unoccupied during a forced replace (symbolic={symbolic})"
        );
    }
}

/// Replacing a destination that is already a link to the same inode leaves
/// `rename` with nothing to do, and the temporary must not survive that.
#[test]
// Android's app-private filesystem refuses hard links.
#[cfg(all(unix, not(any(target_os = "redox", target_os = "android"))))]
fn test_force_replace_same_inode_leaves_no_temp_file() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    at.touch("a");
    at.hard_link("a", "b");

    scene.ucmd().args(&["--force", "a", "b"]).succeeds();

    let leftovers: Vec<_> = std::fs::read_dir(at.as_string())
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned()))
        // gvnix-test's fixture directory carries a `.keep` (upstream's does not)
        .filter(|name| name != "a" && name != "b" && name != ".keep")
        .collect();
    assert!(
        leftovers.is_empty(),
        "forced replace left a temporary behind: {leftovers:?}"
    );
}

#[test]
fn test_symlink_target_dir() {
    let (at, mut ucmd) = at_and_ucmd!();
    let dir = "test_ln_target_dir_dir";
    let file_a = "test_ln_target_dir_file_a";
    let file_b = "test_ln_target_dir_file_b";

    at.touch(file_a);
    at.touch(file_b);
    at.mkdir(dir);

    ucmd.args(&["-s", "-t", dir, file_a, file_b])
        .succeeds()
        .no_stderr();

    let file_a_link = &format!("{dir}/{file_a}");
    assert!(at.is_symlink(file_a_link));
    assert_eq!(at.resolve_link(file_a_link), file_a);

    let file_b_link = &format!("{dir}/{file_b}");
    assert!(at.is_symlink(file_b_link));
    assert_eq!(at.resolve_link(file_b_link), file_b);
}

#[test]
#[cfg(target_os = "linux")]
#[cfg_attr(
    wasi_runner,
    ignore = "WASI: non-utf8 arguments cannot be passed through the spawned test harness"
)]
fn test_symlink_target_dir_non_utf8_source_name() {
    use std::ffi::OsStr;
    use std::fs;
    use std::os::unix::ffi::OsStrExt;

    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    let target_dir = "test_symlink_target_dir_non_utf8";
    let source_bytes = b"source_\xFF\xFE";
    let source_name = OsStr::from_bytes(source_bytes);

    at.mkdir(target_dir);
    at.touch(source_name);

    scene
        .ucmd()
        .args(&["-s", "-t", target_dir])
        .arg(source_name)
        .succeeds()
        .no_stderr();

    let target_dir_path = at.plus(target_dir);
    let mut dir_entries = fs::read_dir(&target_dir_path)
        .expect("reading target directory entries after creating symlink");
    let created_entry = dir_entries
        .next()
        .expect("finding created entry in target directory")
        .expect("reading created target-directory entry");
    assert!(
        dir_entries.next().is_none(),
        "expected only one created entry in target directory"
    );
    assert_eq!(
        created_entry.file_name().as_os_str().as_bytes(),
        source_bytes
    );

    let created_link_path = target_dir_path.join(source_name);
    let created_link_target = fs::read_link(&created_link_path)
        .expect("reading created symlink target in target directory");
    assert_eq!(created_link_target.as_os_str().as_bytes(), source_bytes);
}

#[test]
fn test_symlink_target_dir_from_dir() {
    let (at, mut ucmd) = at_and_ucmd!();
    let dir = "test_ln_target_dir_dir";
    let from_dir = "test_ln_target_dir_from_dir";
    let filename_a = "test_ln_target_dir_file_a";
    let filename_b = "test_ln_target_dir_file_b";
    let file_a = &format!("{from_dir}/{filename_a}");
    let file_b = &format!("{from_dir}/{filename_b}");

    at.mkdir(from_dir);
    at.touch(file_a);
    at.touch(file_b);
    at.mkdir(dir);

    ucmd.args(&["-s", "-t", dir, file_a, file_b])
        .succeeds()
        .no_stderr();

    let file_a_link = &format!("{dir}/{filename_a}");
    assert!(at.is_symlink(file_a_link));
    assert_eq!(&at.resolve_link(file_a_link), file_a);

    let file_b_link = &format!("{dir}/{filename_b}");
    assert!(at.is_symlink(file_b_link));
    assert_eq!(&at.resolve_link(file_b_link), file_b);
}

#[test]
fn test_symlink_overwrite_dir_fail() {
    let (at, mut ucmd) = at_and_ucmd!();
    let path_a = "test_symlink_overwrite_dir_a";
    let path_b = "test_symlink_overwrite_dir_b";

    at.touch(path_a);
    at.mkdir(path_b);

    assert!(
        !ucmd
            .args(&["-s", "-T", path_a, path_b])
            .fails()
            .stderr_str()
            .is_empty()
    );
}

#[test]
fn test_symlink_errors() {
    let (at, mut ucmd) = at_and_ucmd!();
    let dir = "test_symlink_errors_dir";
    let file_a = "test_symlink_errors_file_a";
    let file_b = "test_symlink_errors_file_b";

    at.mkdir(dir);
    at.touch(file_a);
    at.touch(file_b);

    // $ ln -T -t a b
    // ln: cannot combine --target-directory (-t) and --no-target-directory (-T)
    ucmd.args(&["-T", "-t", dir, file_a, file_b]).fails();
}

#[test]
fn test_symlink_verbose() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    let file_a = "test_symlink_verbose_file_a";
    let file_b = "test_symlink_verbose_file_b";

    at.touch(file_a);

    scene
        .ucmd()
        .args(&["-s", "-v", file_a, file_b])
        .succeeds()
        .stdout_only(format!("'{file_b}' -> '{file_a}'\n"));

    // gvnix: the second half of this test adds `-b` and expects
    // `'…' -> '…' (backup: '…~')`, which is the pilot's out-of-scope backup group
    // (spec card §3); the `-v` line itself is the part kept, and it is the same bytes
    // GNU prints (`ln.c:365-367`).
}

#[test]
fn test_symlink_target_only() {
    let (at, mut ucmd) = at_and_ucmd!();
    let dir = "test_symlink_target_only";

    at.mkdir(dir);

    assert!(
        !ucmd
            .args(&["-s", "-t", dir])
            .fails()
            .stderr_str()
            .is_empty()
    );
}

#[test]
fn test_symlink_implicit_target_dir() {
    let (at, mut ucmd) = at_and_ucmd!();
    let dir = "test_symlink_implicit_target_dir";
    // On windows, slashes aren't allowed in symlink targets, so use
    // PathBuf to construct `file` instead of simple "dir/file".
    let filename = "test_symlink_implicit_target_file";
    let path = std::path::PathBuf::from(dir).join(filename);
    let file = path.to_string_lossy().into_owned();

    at.mkdir(dir);
    at.touch(&path);

    ucmd.args(&["-s", &file]).succeeds().no_stderr();

    assert!(at.file_exists(filename));
    assert!(at.is_symlink(filename));
    assert_eq!(at.resolve_link(filename), *file);
}

#[test]
#[cfg_attr(wasi_runner, ignore = "WASI sandbox: host paths not visible")]
fn test_symlink_to_dir_2args() {
    let (at, mut ucmd) = at_and_ucmd!();
    let filename = "test_symlink_to_dir_2args_file";
    let from_file = &format!("{}/{filename}", at.as_string());
    let to_dir = "test_symlink_to_dir_2args_to_dir";
    let to_file = &format!("{to_dir}/{filename}");

    at.mkdir(to_dir);
    at.touch(from_file);

    ucmd.args(&["-s", from_file, to_dir]).succeeds().no_stderr();

    assert!(at.file_exists(to_file));
    assert!(at.is_symlink(to_file));
    assert_eq!(at.resolve_link(to_file), filename);
}

#[test]
fn test_symlink_missing_destination() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "test_symlink_missing_destination";

    at.touch(file);

    // gvnix: upstream asserts its own two-word message exactly; GNU follows it with the
    // usage footer (`ln.c:580-596` → `error (0, 0, …); usage (EXIT_FAILURE);`), so the
    // port keeps the same line as a substring. The footer and the exit code 1 are pinned
    // by `tests/golden/errors.yaml:ln-err-missing-destination`, recorded from GNU.
    ucmd.args(&["-s", "-T", file])
        .fails()
        .stderr_contains(format!("missing destination file operand after '{file}'"));
}

#[test]
fn test_symlink_error_includes_destination() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file = "test_symlink_error_includes_destination";
    let link = "no_such_dir/test_symlink_error_includes_destination";

    at.touch(file);

    ucmd.args(&["-s", file, link]).fails().stderr_is(format!(
        "ln: failed to create symbolic link '{link}': No such file or directory\n"
    ));
}

#[test]
fn test_symlink_relative() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file_a = "test_symlink_relative_a";
    let link = "test_symlink_relative_link";

    at.touch(file_a);

    // relative symlink
    ucmd.args(&["-r", "-s", file_a, link]).succeeds();
    assert!(at.is_symlink(link));
    assert_eq!(at.resolve_link(link), file_a);
}

#[test]
fn test_symlink_relative_path() {
    let (at, mut ucmd) = at_and_ucmd!();
    let dir = "test_symlink_existing_dir";
    let file_a = "test_symlink_relative_a";
    let link = "test_symlink_relative_link";
    let multi_dir =
        "test_symlink_existing_dir/../test_symlink_existing_dir/../test_symlink_existing_dir/../";
    let p = std::path::PathBuf::from(multi_dir).join(file_a);
    at.mkdir(dir);

    // relative symlink
    // Thanks to -r, all the ../ should be resolved to a single file
    let ptext = p.to_string_lossy().into_owned();
    ucmd.args(&["-r", "-s", "-v", &ptext, link])
        .succeeds()
        .stdout_only(format!("'{link}' -> '{file_a}'\n"));
    assert!(at.is_symlink(link));
    assert_eq!(at.resolve_link(link), file_a);

    // Run the same command without -r to verify that we keep the full
    // crazy path
    let (at, mut ucmd) = at_and_ucmd!();
    ucmd.args(&["-s", "-v", &ptext, link])
        .succeeds()
        .stdout_only(format!("'{link}' -> '{}'\n", p.to_string_lossy()));
    assert!(at.is_symlink(link));
    assert_eq!(at.resolve_link(link), p.to_string_lossy());
}

#[test]
fn test_symlink_relative_dir() {
    let (at, mut ucmd) = at_and_ucmd!();

    let dir = "test_symlink_existing_dir";
    let link = "test_symlink_existing_dir_link";

    at.mkdir(dir);

    ucmd.args(&["-s", "-r", dir, link]).succeeds().no_stderr();
    assert!(at.dir_exists(dir));
    assert!(at.is_symlink(link));
    assert_eq!(at.resolve_link(link), dir);
}

#[test]
fn test_symlink_no_deref_dir() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    let dir1 = "foo";
    let dir2 = "bar";
    let link = "baz";

    at.mkdir(dir1);
    at.mkdir(dir2);
    scene
        .ucmd()
        .args(&["-s", dir2, link])
        .succeeds()
        .no_stderr();
    assert!(at.dir_exists(dir1));
    assert!(at.dir_exists(dir2));
    assert!(at.is_symlink(link));
    assert_eq!(at.resolve_link(link), dir2);

    // try the normal behavior
    scene
        .ucmd()
        .args(&["-sf", dir1, link])
        .succeeds()
        .no_stderr();
    assert!(at.dir_exists(dir1));
    assert!(at.dir_exists(dir2));
    assert!(at.is_symlink("baz/foo"));
    assert_eq!(at.resolve_link("baz/foo"), dir1);

    // Doesn't work without the force
    scene.ucmd().args(&["-sn", dir1, link]).fails();

    // Try with the no-deref
    scene
        .ucmd()
        .args(&["-sfn", dir1, link])
        .succeeds()
        .no_stderr();
    assert!(at.dir_exists(dir1));
    assert!(at.dir_exists(dir2));
    assert!(at.is_symlink(link));
    assert_eq!(at.resolve_link(link), dir1);
}

#[test]
fn test_symlink_no_deref_file_in_destination_dir() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    let file1 = "foo";
    let file2 = "bar";

    let dest = "baz";

    let link1 = "baz/foo";
    let link2 = "baz/bar";

    at.touch(file1);
    at.touch(file2);
    at.mkdir(dest);

    assert!(at.file_exists(file1));
    assert!(at.file_exists(file2));
    assert!(at.dir_exists(dest));

    // -n and -f should work alone
    scene
        .ucmd()
        .args(&["-sn", file1, dest])
        .succeeds()
        .no_stderr();
    assert!(at.is_symlink(link1));
    assert_eq!(at.resolve_link(link1), file1);

    scene
        .ucmd()
        .args(&["-sf", file1, dest])
        .succeeds()
        .no_stderr();
    assert!(at.is_symlink(link1));
    assert_eq!(at.resolve_link(link1), file1);

    // -n alone should fail if destination exists already (it should now)
    scene.ucmd().args(&["-sn", file1, dest]).fails();

    // -nf should also work
    scene
        .ucmd()
        .args(&["-snf", file1, dest])
        .succeeds()
        .no_stderr();
    assert!(at.is_symlink(link1));
    assert_eq!(at.resolve_link(link1), file1);

    scene
        .ucmd()
        .args(&["-snf", file1, file2, dest])
        .succeeds()
        .no_stderr();
    assert!(at.is_symlink(link1));
    assert_eq!(at.resolve_link(link1), file1);
    assert!(at.is_symlink(link2));
    assert_eq!(at.resolve_link(link2), file2);
}

#[test]
fn test_symlink_no_deref_file() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    let file1 = "foo";
    let file2 = "bar";
    let link = "baz";

    at.touch(file1);
    at.touch(file2);
    scene
        .ucmd()
        .args(&["-s", file2, link])
        .succeeds()
        .no_stderr();
    assert!(at.file_exists(file1));
    assert!(at.file_exists(file2));
    assert!(at.is_symlink(link));
    assert_eq!(at.resolve_link(link), file2);

    // try the normal behavior
    scene
        .ucmd()
        .args(&["-sf", file1, link])
        .succeeds()
        .no_stderr();
    assert!(at.file_exists(file1));
    assert!(at.file_exists(file2));
    assert!(at.is_symlink("baz"));
    assert_eq!(at.resolve_link("baz"), file1);

    // Doesn't work without the force
    scene.ucmd().args(&["-sn", file1, link]).fails();

    // Try with the no-deref
    scene.ucmd().args(&["-sfn", file1, link]).succeeds();
    assert!(at.file_exists(file1));
    assert!(at.file_exists(file2));
    assert!(at.is_symlink(link));
    assert_eq!(at.resolve_link(link), file1);
}

#[test]
fn test_relative_requires_symbolic() {
    new_ucmd!().args(&["-r", "foo", "bar"]).fails();
}

#[test]
fn test_relative_target_with_no_parent() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.write("src", "data");
    ucmd.args(&["-rsfT", "src", ""]).fails_with_code(1);
}

#[test]
fn test_relative_dst_already_symlink() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.touch("file1");
    at.symlink_file("file1", "file2");
    ucmd.args(&["-srf", "file1", "file2"]).succeeds();
    assert!(at.is_symlink("file2"));
}

#[test]
#[cfg_attr(
    wasi_runner,
    ignore = "WASI: read_link on absolute paths fails under wasmtime via spawned test harness"
)]
fn test_relative_src_already_symlink() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.touch("file1");
    at.symlink_file("file1", "file2");
    ucmd.args(&["-sr", "file2", "file3"]).succeeds();
    assert!(at.resolve_link("file3").ends_with("file1"));
}

#[test]
fn test_relative_recursive() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.mkdir("dir");
    ucmd.args(&["-sr", "dir", "dir/recursive"]).succeeds();
    assert_eq!(at.resolve_link("dir/recursive"), ".");
}

#[test]
fn test_hard_logical() {
    let (at, mut ucmd) = at_and_ucmd!();
    let file_a = "file1";
    let link = "symlink1";
    let target = "hard-to-a";
    at.touch(file_a);
    at.symlink_file(file_a, link);

    ucmd.args(&["-P", "-L", link, target]);
    assert!(!at.is_symlink(target));

    // gvnix: upstream's next lines assert that `-P -L -s symlink1 hard-to-a2` does not
    // make a symbolic link. GNU says it does — "Using -s ignores -L and -P"
    // (`ln.c:457-459`) — and so does `tests/golden/text.yaml:ln-s-ignores-L`, recorded
    // from the pinned GNU. See "Upstream bugs found" in UPSTREAM.md.
}

#[test]
fn test_hard_logical_non_exit_fail() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    let file_a = "/no-such-dir";
    let link = "hard-to-dangle";

    at.relative_symlink_dir(file_a, "no-such-dir");

    scene
        .ucmd()
        .args(&["-L", "no-such-dir", link])
        .fails()
        .stderr_contains("failed to access 'no-such-dir'");
}

#[test]
fn test_hard_logical_dir_fail() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    let dir = "d";
    at.mkdir(dir);
    let target = "link-to-dir";

    // gvnix: upstream leaves this `UCommand` un-run (its harness spawns on drop, this one
    // does not), which makes the fixture it then tests empty. Run it, as the test means
    // to.
    scene.ucmd().args(&["-s", dir, target]).succeeds();

    // gvnix: upstream expects `failed to create hard link 'hard-to-dir-link'`; GNU
    // refuses the directory first — `%s: hard link not allowed for directory`
    // (`ln.c:203-208`, measured with `cargo xtask gnu-run ln -- -L link-to-dir x`).
    scene
        .ucmd()
        .args(&["-L", target, "hard-to-dir-link"])
        .fails()
        .stderr_contains("hard link not allowed for directory");
}

#[test]
fn test_symlink_remove_existing_same_src_and_dest() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.touch("a");
    at.write("a", "sample");
    ucmd.args(&["-sf", "a", "a"])
        .fails_with_code(1)
        .stderr_contains("'a' and 'a' are the same file");
    assert!(at.file_exists("a") && !at.symlink_exists("a"));
    assert_eq!(at.read("a"), "sample");
}

#[test]
fn test_force_same_file_detected_after_canonicalization() {
    let (at, mut ucmd) = at_and_ucmd!();

    at.write("file", "hello");

    ucmd.args(&["-f", "file", "./file"])
        .fails_with_code(1)
        .stderr_contains("are the same file");

    assert!(at.file_exists("file"));
    assert_eq!(at.read("file"), "hello");
}

#[test]
#[cfg(not(target_os = "android"))]
fn test_force_ln_existing_hard_link_entry() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    at.write("file", "hardlink\n");
    at.mkdir("dir");

    scene.ucmd().args(&["file", "dir"]).succeeds().no_stderr();
    assert!(at.file_exists("dir/file"));

    scene.ucmd().args(&["-f", "file", "dir"]).succeeds();

    assert!(at.file_exists("file"));
    assert!(at.file_exists("dir/file"));
    assert_eq!(at.read("file"), "hardlink\n");
    assert_eq!(at.read("dir/file"), "hardlink\n");

    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let source_inode = at.metadata("file").ino();
        let target_inode = at.metadata("dir/file").ino();
        assert_eq!(source_inode, target_inode);
    }
}

#[test]
#[cfg(not(target_os = "android"))]
fn test_ln_seen_file() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.mkdir("a");
    at.mkdir("b");
    at.mkdir("c");
    at.write("a/f", "a");
    at.write("b/f", "b");

    // gvnix: upstream tracks every destination it made, with or without `-f`, so it
    // reports `will not overwrite just-created`. GNU builds that table only when a
    // clobber is possible — `2 <= n_files && remove_existing_files && !symbolic_link`
    // (`ln.c:644-663`) — so without `-f` the second link is the plain `EEXIST`.
    // With `-f` both agree, which is what `ln-just-created` records; here the port
    // asserts GNU's answer for GNU's arguments.
    let result = ts.ucmd().arg("a/f").arg("b/f").arg("c").fails();

    #[cfg(unix)]
    assert!(
        result
            .stderr_str()
            .contains("failed to create hard link 'c/f': File exists")
    );

    assert!(at.plus("c").join("f").exists());
    // b/f still exists
    assert!(at.plus("b").join("f").exists());
    // a/f still exists
    assert!(at.plus("a").join("f").exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // Check inode numbers
        let inode_a_f = at.plus("a").join("f").metadata().unwrap().ino();
        let inode_b_f = at.plus("b").join("f").metadata().unwrap().ino();
        let inode_c_f = at.plus("c").join("f").metadata().unwrap().ino();

        assert_eq!(
            inode_a_f, inode_c_f,
            "Inode numbers of a/f and c/f should be equal"
        );
        assert_ne!(
            inode_b_f, inode_c_f,
            "Inode numbers of b/f and c/f should not be equal"
        );
    }
}

/// The same table, with `-f`: GNU's `will not overwrite just-created`.
#[test]
#[cfg(not(target_os = "android"))]
fn test_ln_seen_file_force() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.mkdir("a");
    at.mkdir("b");
    at.mkdir("c");
    at.write("a/f", "a");
    at.write("b/f", "b");

    let result = ts.ucmd().args(&["-f", "a/f", "b/f", "c"]).fails();
    assert!(
        result
            .stderr_str()
            .contains("will not overwrite just-created 'c/f' with 'b/f'")
    );
    assert_eq!(at.read("c/f"), "a");
}

#[test]
#[cfg(target_os = "linux")]
#[cfg_attr(wasi_runner, ignore = "WASI: argv/filenames must be valid UTF-8")]
fn test_ln_non_utf8_paths() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    // Create a test file with non-UTF-8 bytes in the name
    let non_utf8_bytes = b"test_\xFF\xFE.txt";
    let non_utf8_name = OsStr::from_bytes(non_utf8_bytes);
    let non_utf8_link_bytes = b"link_\xFF\xFE.txt";
    let non_utf8_link_name = OsStr::from_bytes(non_utf8_link_bytes);

    // Create the actual file
    at.touch(non_utf8_name);

    // Test creating a hard link with non-UTF-8 file names
    scene
        .ucmd()
        .arg(non_utf8_name)
        .arg(non_utf8_link_name)
        .succeeds();

    // Both files should exist
    assert!(at.file_exists(non_utf8_name));
    assert!(at.file_exists(non_utf8_link_name));

    // Test creating a symbolic link with non-UTF-8 file names
    let symlink_bytes = b"symlink_\xFF\xFE.txt";
    let symlink_name = OsStr::from_bytes(symlink_bytes);

    scene
        .ucmd()
        .args(&["-s"])
        .arg(non_utf8_name)
        .arg(symlink_name)
        .succeeds();

    // Check if symlink was created successfully
    let symlink_path = at.plus(symlink_name);
    assert!(symlink_path.is_symlink());
}

#[test]
fn test_ln_hard_link_dir() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    at.mkdir("dir");

    scene
        .ucmd()
        .args(&["dir", "dir_link"])
        .fails()
        .stderr_contains("hard link not allowed for directory");
}

#[test]
fn test_ln_no_dereference_symbolic() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    at.mkdir("a");
    at.symlink_dir("a", "b");
    at.touch("x");
    // gvnix: upstream's text is uucore's error wording; GNU's is `File exists`
    // (`ln.c:372-383` + `strerror`), which is what `ln-n-hard-dir-symlink` records.
    scene
        .ucmd()
        .args(&["-n", "x", "b"])
        .fails()
        .stderr_contains("File exists");
    assert!(!at.file_exists("a/x"));
    // gvnix: the rest of the test uses `-b` (out of scope, spec card §3).
}

#[test]
fn test_hard_link_force_failed_link_keeps_destination() {
    // Regression for #14550: a failed forced link must not delete the destination.
    let (at, mut ucmd) = at_and_ucmd!();
    at.write("dst", "keep\n");

    ucmd.args(&["-f", "no_such_source", "dst"]).fails();

    assert!(at.file_exists("dst"));
    assert_eq!(at.read("dst"), "keep\n");
}
