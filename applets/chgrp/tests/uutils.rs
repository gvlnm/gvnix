// upstream: tests/by-util/test_chgrp.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2). Every test of that file appears
//! here under its upstream name, except the four `--from` tests, which are listed under
//! "Excluded upstream tests" in UPSTREAM.md: `--from` is a uutils extension GNU's chgrp
//! does not have, and ours refuses it like GNU does (measured:
//! `cargo xtask gnu-run chgrp -- --from=x f` → `chgrp: unrecognized option '--from=x'`;
//! golden case `chgrp-from`). Run with `cargo xtask uutils-tests chgrp`.
//!
//! The ports are verbatim except for the imports (`uutests` → `gvnix_test`, `rustix` →
//! `id(1)`), the places where upstream's expectation is not the pinned GNU's, and the
//! `cfg` variants: gvnix builds the applet for UNIX with Linux as the reference (card §6),
//! so the `target_vendor = "apple"` and `android` variants of `test_reference` are folded
//! into the one `test_reference` here, whose body is the Linux one. Each changed place
//! carries an `// gvnix:` comment with the measured reference behaviour
//! (`cargo xtask gnu-run chgrp -- …`); the list is in UPSTREAM.md, "Upstream bugs
//! found".
//!
//! The most frequent of those is the one that recurs here, so it is named once: the
//! report line of a failed change (`failed to change group of …`) is printed with
//! `printf` to **stdout** (`chown-core.c:197`, shared with chgrp), while the
//! `changing group of …: <errno>` diagnostic goes to stderr. Measured:
//!
//! ```text
//! $ cargo xtask gnu-run chgrp -- -v root f
//! chgrp: changing group of 'f': Operation not permitted      # stderr
//! failed to change group of 'f' from ubuntu to root          # stdout
//! ```

#![allow(clippy::too_many_lines, unused_imports)]

use gvnix_test::util::TestScenario;
use gvnix_test::util_name;
use gvnix_test::{at_and_ucmd, new_ucmd};
use std::os::unix::fs::MetadataExt;

// ---------------------------------------------------------------------------------
// The `rustix` helpers of upstream's file, without the dependency (04 §1).
// ---------------------------------------------------------------------------------

/// `rustix::process::getegid().as_raw()` of upstream's tests: the effective gid, from
/// `id -g` when the databases can name it, else from `geteuid`'s group table… there is no
/// such table here, so a machine that cannot answer is one where these tests are skipped
/// by the callers' own guards (as upstream skips where `getgroups()` is empty).
fn primary_gid(ts: &TestScenario) -> Option<String> {
    let result = ts.cmd("id").arg("-g").run();
    if !result.succeeded() {
        return None;
    }
    let gid = String::from(result.stdout_str().trim());
    if gid.is_empty() { None } else { Some(gid) }
}

/// `rustix::process::getgroups()` of upstream's tests, as `id -G`: the supplementary
/// groups. The primary group is prepended by `two_groups` when `id -g` names it and
/// `id -G` does not repeat it.
fn supplementary_gids(ts: &TestScenario) -> Vec<u32> {
    let result = ts.cmd("id").arg("-G").run();
    if !result.succeeded() {
        return Vec::new();
    }
    String::from(result.stdout_str())
        .split_whitespace()
        .filter_map(|g| g.parse::<u32>().ok())
        .collect()
}

/// The two distinct groups `test_traverse_symlinks` and friends need: primary first.
/// Empty when the machine has fewer than two, where upstream's tests `return`.
fn two_groups(ts: &TestScenario) -> Vec<u32> {
    let mut groups: Vec<u32> = vec![];
    if let Some(g) = primary_gid(ts).and_then(|g| g.parse::<u32>().ok()) {
        groups.push(g);
    }
    for g in supplementary_gids(ts) {
        if !groups.contains(&g) {
            groups.push(g);
        }
    }
    if groups.len() < 2 {
        return Vec::new();
    }
    groups
}

/// `rustix::process::getegid().is_root()` of upstream's guards.
fn euid_is_root() -> bool {
    std::process::Command::new("id")
        .arg("-u")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim() == "0")
        .unwrap_or(false)
}

// ---------------------------------------------------------------------------------

#[test]
fn test_invalid_option() {
    new_ucmd!().arg("-w").arg("/").fails();
}

#[test]
fn test_invalid_arg() {
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}

// we should always get both arguments, regardless of whether --reference was used
#[test]
fn test_help() {
    new_ucmd!()
        .arg("--help")
        .succeeds()
        .stdout_contains("Arguments:");
}

#[test]
fn test_help_ref() {
    new_ucmd!()
        .arg("--help")
        .arg("--reference=ref_file")
        .succeeds()
        .stdout_contains("Arguments:");
}

#[test]
fn test_ref_help() {
    new_ucmd!()
        .arg("--reference=ref_file")
        .arg("--help")
        .succeeds()
        .stdout_contains("Arguments:");
}

#[test]
fn test_invalid_group() {
    // gvnix: GNU quotes with the typographic pair ‘…’, not the ASCII pair; the reference
    // prints `chgrp: invalid group: ‘__nosuchgroup__’` (measured).
    new_ucmd!()
        .arg("__nosuchgroup__")
        .arg("/")
        .fails()
        .stderr_is("chgrp: invalid group: ‘__nosuchgroup__’\n");
}

#[test]
fn test_error_1() {
    if !euid_is_root() {
        new_ucmd!().arg("bin").arg("/dev").fails().stderr_contains(
            // linux fails with "Operation not permitted (os error 1)"
            // because of insufficient permissions
            "chgrp: changing group of '/dev': ",
        );
    }
}

#[test]
fn test_fail_silently() {
    if !euid_is_root() {
        for opt in ["-f", "--silent", "--quiet", "--sil", "--qui"] {
            new_ucmd!()
                .arg(opt)
                .arg("bin")
                .arg("/dev")
                .run()
                .fails_silently();
        }
    }
}

#[test]
fn test_preserve_root() {
    // It's weird that on OS X, `realpath /etc/..` returns '/private'
    new_ucmd!()
        .arg("--preserve-root")
        .arg("-R")
        .arg("bin")
        .arg("/")
        .fails()
        .stderr_is("chgrp: it is dangerous to operate recursively on '/'\nchgrp: use --no-preserve-root to override this failsafe\n");
    for d in [
        "/////dev///../../../../",
        "../../../../../../../../../../../../../../",
        "./../../../../../../../../../../../../../../",
    ] {
        let expected_error = format!(
            "chgrp: it is dangerous to operate recursively on '{d}' (same as '/')\nchgrp: use --no-preserve-root to override this failsafe\n",
        );
        new_ucmd!()
            .arg("--preserve-root")
            .arg("-R")
            .arg("bin")
            .arg(d)
            .fails()
            .stderr_is(expected_error);
    }
}

#[test]
fn test_preserve_root_symlink() {
    let file = "test_chgrp_symlink2root";
    for d in [
        "/",
        "//",
        "///",
        "////dev//../../../../",
        "..//../../..//../..//../../../../../../../../",
        ".//../../../../../../..//../../../../../../../",
    ] {
        let (at, mut ucmd) = at_and_ucmd!();
        at.symlink_file(d, file);
        let expected_error = "chgrp: it is dangerous to operate recursively on 'test_chgrp_symlink2root' (same as '/')\nchgrp: use --no-preserve-root to override this failsafe\n";
        ucmd.arg("--preserve-root")
            .arg("-HR")
            .arg("bin")
            .arg(file)
            .fails()
            .stderr_is(expected_error);
    }

    let (at, mut ucmd) = at_and_ucmd!();
    at.symlink_file("///dev", file);
    ucmd.arg("--preserve-root")
        .arg("-HR")
        .arg("bin").arg(format!(".//{file}/..//..//../../"))
        .fails()
        .stderr_is("chgrp: it is dangerous to operate recursively on './/test_chgrp_symlink2root/..//..//../../' (same as '/')\nchgrp: use --no-preserve-root to override this failsafe\n");

    let (at, mut ucmd) = at_and_ucmd!();
    at.symlink_file("/", "__root__");
    ucmd.arg("--preserve-root")
        .arg("-R")
        .arg("bin").arg("__root__/.")
        .fails()
        .stderr_is("chgrp: it is dangerous to operate recursively on '__root__/.' (same as '/')\nchgrp: use --no-preserve-root to override this failsafe\n");
}

#[test]
fn test_preserve_root_symlink_cwd_root() {
    new_ucmd!()
        .current_dir("/")
        .arg("--preserve-root")
        .arg("-R")
        .arg("bin").arg(".")
        .fails()
        .stderr_is("chgrp: it is dangerous to operate recursively on '.' (same as '/')\nchgrp: use --no-preserve-root to override this failsafe\n");
    new_ucmd!()
        .current_dir("/")
        .arg("--preserve-root")
        .arg("-R")
        .arg("bin").arg("/.")
        .fails()
        .stderr_is("chgrp: it is dangerous to operate recursively on '/.' (same as '/')\nchgrp: use --no-preserve-root to override this failsafe\n");
    new_ucmd!()
        .current_dir("/")
        .arg("--preserve-root")
        .arg("-R")
        .arg("bin").arg("..")
        .fails()
        .stderr_is("chgrp: it is dangerous to operate recursively on '..' (same as '/')\nchgrp: use --no-preserve-root to override this failsafe\n");
    new_ucmd!()
        .current_dir("/")
        .arg("--preserve-root")
        .arg("-R")
        .arg("bin").arg("/..")
        .fails()
        .stderr_is("chgrp: it is dangerous to operate recursively on '/..' (same as '/')\nchgrp: use --no-preserve-root to override this failsafe\n");
    new_ucmd!()
        .current_dir("/")
        .arg("--preserve-root")
        .arg("-R")
        .arg("bin")
        .arg("...")
        .fails()
        .stderr_is("chgrp: cannot access '...': No such file or directory\n");
}

#[test]
fn test_reference() {
    // gvnix: upstream guards this on `is_wsl_1()`, which is `uucore` (04 §1) and a
    // Microsoft-WSL-only concern; gvnix's reference is Linux, so the guard is `euid` only.
    // gvnix: the `failed to change` line is on **stdout**, not stderr (see the header);
    // the two upstream variants differ only in that comment, and the Linux body is kept.
    if !euid_is_root() {
        new_ucmd!()
            .arg("-v")
            .arg("--reference=/etc/passwd")
            .arg("/etc")
            .fails()
            // group name can differ, so just check the first part of the message
            .stderr_contains("chgrp: changing group of '/etc': Operation not permitted")
            .stdout_contains("failed to change group of '/etc' from ");
    }
}

#[test]
fn test_reference_multi_no_equal() {
    // gvnix: upstream never creates `ref_file`, so this fails on the reference with
    // `failed to get attributes of 'ref_file'` (measured); the test means "two operands
    // after --reference, the option spelled without `=`", so the files are created.
    let (at, mut ucmd) = at_and_ucmd!();
    at.touch("ref_file");
    at.touch("file1");
    at.touch("file2");
    ucmd.arg("-v")
        .arg("--reference")
        .arg("ref_file")
        .arg("file1")
        .arg("file2")
        .succeeds()
        .stdout_contains("group of 'file1' retained as ")
        .stdout_contains("\ngroup of 'file2' retained as ")
        .no_stderr();
}

#[test]
fn test_reference_last() {
    // gvnix: as above, `ref_file` is created.
    let (at, mut ucmd) = at_and_ucmd!();
    at.touch("ref_file");
    at.touch("file1");
    at.touch("file2");
    at.touch("file3");
    ucmd.arg("-v")
        .arg("file1")
        .arg("file2")
        .arg("file3")
        .arg("--reference")
        .arg("ref_file")
        .succeeds()
        .stdout_contains("group of 'file1' retained as ")
        .stdout_contains("\ngroup of 'file2' retained as ")
        .stdout_contains("\ngroup of 'file3' retained as ")
        .no_stderr();
}

#[test]
fn test_missing_files() {
    // gvnix: upstream expects its own clap-style `error: the following required arguments
    // were not provided` (`test_chgrp.rs:246-252`); GNU chgrp says `missing operand
    // after …` with the Try line (measured).
    new_ucmd!()
        .arg("-v")
        .arg("groupname")
        .fails()
        .stderr_contains(
            "chgrp: missing operand after ‘groupname’\nTry 'chgrp --help' for more information.",
        );
}

#[test]
fn test_big_p() {
    if !euid_is_root() {
        new_ucmd!()
            .arg("-RP")
            .arg("bin")
            .arg("/proc/self/cwd")
            .fails()
            .stderr_contains(
                "chgrp: changing group of '/proc/self/cwd': Operation not permitted\n",
            );
    }
}

#[test]
fn test_big_h() {
    if !euid_is_root() {
        assert!(
            new_ucmd!()
                .arg("-RH")
                .arg("bin")
                .arg("/proc/self/fd")
                .fails()
                .stderr_str()
                .lines()
                .fold(0, |acc, _| acc + 1)
                > 1
        );
    }
}

#[test]
fn basic_succeeds() {
    // gvnix: upstream takes `getgroups().first()`; the primary group is the one an
    // unprivileged process may always ask for (`id -g`).
    let ts = TestScenario::new(util_name!());
    let Some(group) = primary_gid(&ts) else {
        return;
    };
    let (at, mut ucmd) = (ts.fixtures.clone(), ts.ucmd());
    at.touch("f1");
    ucmd.arg(group).arg("f1").succeeds().no_output();
}

#[test]
fn test_no_change() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.touch("file");
    ucmd.arg("").arg(at.plus("file")).succeeds();
}

#[test]
fn test_permission_denied() {
    use std::os::unix::prelude::PermissionsExt;

    // gvnix: upstream expects uutils' own `cannot access 'dir'`; the reference says
    // `cannot read directory 'dir': Permission denied` for an operand directory it
    // cannot open (measured, `cargo xtask gnu-run chgrp -- -R 1000 d0`).
    let ts = TestScenario::new(util_name!());
    let Some(group) = primary_gid(&ts) else {
        return;
    };
    let (at, mut ucmd) = (ts.fixtures.clone(), ts.ucmd());
    at.mkdir("dir");
    at.touch("dir/file");
    std::fs::set_permissions(at.plus("dir"), PermissionsExt::from_mode(0o0000)).unwrap();
    ucmd.arg("-R")
        .arg(&group)
        .arg("dir")
        .fails()
        .stderr_only("chgrp: cannot read directory 'dir': Permission denied\n");
}

#[test]
fn test_subdir_permission_denied() {
    use std::os::unix::prelude::PermissionsExt;

    // gvnix: as above: `cannot read directory`, not uutils' `cannot access` (measured).
    let ts = TestScenario::new(util_name!());
    let Some(group) = primary_gid(&ts) else {
        return;
    };
    let (at, mut ucmd) = (ts.fixtures.clone(), ts.ucmd());
    at.mkdir("dir");
    at.mkdir("dir/subdir");
    at.touch("dir/subdir/file");
    std::fs::set_permissions(at.plus("dir/subdir"), PermissionsExt::from_mode(0o0000)).unwrap();
    ucmd.arg("-R")
        .arg(&group)
        .arg("dir")
        .fails()
        .stderr_only("chgrp: cannot read directory 'dir/subdir': Permission denied\n");
}

#[test]
fn test_traverse_symlinks() {
    use std::os::unix::fs::MetadataExt;
    let ts = TestScenario::new(util_name!());
    let groups = two_groups(&ts);
    if groups.len() < 2 {
        return;
    }
    let (first_group, second_group) = (groups[0], groups[1]);

    let at = &ts.fixtures;
    at.mkdir("dir");
    at.mkdir("dir2");
    at.touch("dir2/file");
    at.mkdir("dir3");
    at.touch("dir3/file");
    at.symlink_dir("dir2", "dir/dir2_ln");
    at.symlink_dir("dir3", "dir3_ln");

    ts.ucmd()
        .arg(first_group.to_string())
        .arg("dir2/file")
        .arg("dir3/file")
        .succeeds();

    assert_eq!(at.plus("dir2/file").metadata().unwrap().gid(), first_group);
    assert_eq!(at.plus("dir3/file").metadata().unwrap().gid(), first_group);

    // gvnix: upstream builds this with `scenario.ccmd("chgrp")` on a `TestScenario` and
    // reuses one `UCommand` across the loop; `gvnix_test` allows one run per command, so
    // each iteration builds its own. The loop also runs on one tree for all four rows,
    // and `-H` leaves `dir3/file` on the second group (`chgrp -RH dir3_ln` follows the
    // command-line link: GNU's `-H` follows command-line symlinks and only refuses the
    // ones inside the walk — measured on the clean tree), so each row resets the two
    // asserted files to the first group first; upstream's own rows pass in that order
    // only because its `-H` does not follow. The walk's symlinks are left where the rows
    // put them: no assertion looks at them, and Linux may refuse to take a link back.
    for (args, traverse_first, traverse_second) in [
        (&[][..] as &[&str], false, false),
        (&["-H"][..], true, false),
        (&["-P"][..], false, false),
        (&["-L"][..], true, true),
    ] {
        ts.ucmd()
            .arg(first_group.to_string())
            .arg("dir2/file")
            .arg("dir3/file")
            .succeeds();
        let mut ucmd = ts.ucmd();
        ucmd.arg("-R");
        for a in args {
            ucmd.arg(*a);
        }
        ucmd.arg(second_group.to_string())
            .arg("dir")
            .arg("dir3_ln")
            .succeeds()
            .no_stderr();

        assert_eq!(
            at.plus("dir2/file").metadata().unwrap().gid(),
            if traverse_second {
                second_group
            } else {
                first_group
            },
            "{args:?}"
        );
        assert_eq!(
            at.plus("dir3/file").metadata().unwrap().gid(),
            if traverse_first {
                second_group
            } else {
                first_group
            },
            "{args:?}"
        );
    }
}

#[test]
fn test_verbosity_messages() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;

    at.touch("ref_file");
    at.touch("target_file");

    ts.ucmd()
        .arg("-v")
        .arg("--reference=ref_file")
        .arg("target_file")
        .succeeds()
        .stdout_contains("group of 'target_file' retained as ")
        .no_stderr();
}

#[test]
fn test_chgrp_non_utf8_paths() {
    let (at, mut ucmd) = at_and_ucmd!();

    let filename = {
        use std::os::unix::ffi::OsStringExt;
        std::ffi::OsString::from_vec(vec![0xFF, 0xFE])
    };
    std::fs::write(at.plus(&filename), b"test content").unwrap();

    // gvnix: `getegid()` → `id -g` (see `primary_gid`).
    let ts = TestScenario::new(util_name!());
    let Some(current_gid) = primary_gid(&ts) else {
        return;
    };

    ucmd.arg(current_gid).arg(&filename).succeeds();
}

#[test]
fn test_chgrp_recursive_on_file() {
    // Test for regression where `chgrp -R` on a regular file would fail
    // with "Not a directory" error. This should succeed since there's nothing
    // to recurse into, similar to GNU chgrp behavior.
    // equivalent of tests/chgrp/recurse in GNU coreutils
    // gvnix: `getegid()` → `id -g` (see `primary_gid`).
    let ts = TestScenario::new(util_name!());
    let Some(current_gid) = primary_gid(&ts) else {
        return;
    };
    let (at, mut ucmd) = (ts.fixtures.clone(), ts.ucmd());

    at.touch("regular_file");

    ucmd.arg("-R")
        .arg(&current_gid)
        .arg("regular_file")
        .succeeds()
        .no_stderr();

    assert_eq!(
        at.plus("regular_file").metadata().unwrap().gid(),
        current_gid.parse::<u32>().unwrap()
    );
}

#[test]
fn test_chgrp_exit_code_not_being_overwritten_by_last_file() {
    use std::os::unix::prelude::PermissionsExt;

    // gvnix: `getegid()` → `id -g` (see `primary_gid`).
    let ts = TestScenario::new(util_name!());
    let Some(current_gid) = primary_gid(&ts) else {
        return;
    };
    let (at, mut ucmd) = (ts.fixtures.clone(), ts.ucmd());
    at.mkdir("dir");
    at.mkdir("dir/a");
    at.mkdir("dir/b");
    at.touch("dir/b/file");
    at.touch("dir/a/file");
    std::fs::set_permissions(at.plus("dir/a"), PermissionsExt::from_mode(0o0000)).unwrap();

    // chgrp walks the dir alphabetically. Dir a does not have permissions so it fails, dir b does have
    // permissions so it succeeds. We check that the overall command does fail although the
    // last step succeeded.

    ucmd.arg("-R").arg(&current_gid).arg("dir").fails();
}

#[test]
fn verbose_missing_file_write_error_is_reported_not_panic() {
    use std::fs::File;
    let dev_full = File::options().write(true).open("/dev/full").unwrap();
    // gvnix: `getegid()` → `id -g` (see `primary_gid`).
    let ts = TestScenario::new(util_name!());
    let Some(gid) = primary_gid(&ts) else { return };
    new_ucmd!()
        .arg("--verbose")
        .arg(&gid)
        .arg("does-not-exist")
        .set_stdout(dev_full)
        .fails_with_code(1)
        .stderr_contains("chgrp: write error: No space left on device");
}
