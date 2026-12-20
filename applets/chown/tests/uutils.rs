// upstream: tests/by-util/test_chown.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2). Every test of that file appears
//! here under its upstream name; the ones that are not ported at all, and the rows of a
//! ported test that are dropped, are listed under "Excluded upstream tests" in
//! UPSTREAM.md with the reason. Run with `cargo xtask uutils-tests chown`.
//!
//! The ports are verbatim except for the imports (`uutests` → `gvnix_test`) and the places
//! where upstream's expectation is not the pinned GNU's. Each such place carries an
//! `// gvnix:` comment with the measured reference behaviour
//! (`cargo xtask gnu-run chown -- …`); the list is in UPSTREAM.md, "Upstream bugs
//! found".
//!
//! The most frequent of those is one that recurs in a dozen tests, so it is named here
//! once: upstream asserts the report line of a failed change on **stderr**
//! (`.stderr_contains("failed to change")`), while `describe_change` writes it with
//! `printf` to **stdout** (`chown-core.c:197`) and only the `changing ownership of …:
//! <errno>` diagnostic goes to stderr. Measured:
//!
//! ```text
//! $ cargo xtask gnu-run chown -- -v 0 f
//! chown: changing ownership of 'f': Operation not permitted      # stderr
//! failed to change ownership of 'f' from ubuntu to 0             # stdout
//! ```
//!
//! The four `test_*uid*`/`test_*grp*` tests are upstream's unit tests of
//! `uucore::entries` (`test_chown.rs:57-86`). `uucore` is a forbidden dependency
//! (04 §1), so they are ported as tests of the same behaviour through the binary: a name
//! that resolves reaches `chown(2)` and is refused there, a name that does not is refused
//! by the spec parser, and an id with no entry in the databases is printed as its number.

#![allow(clippy::too_many_lines, unused_imports)]

use gvnix_test::util::{CmdResult, TestScenario, is_ci, run_ucmd_as_root};
use gvnix_test::util_name;
use gvnix_test::{at_and_ucmd, new_ucmd};
use std::os::unix::fs::MetadataExt;

/// Whether skipping is acceptable: upstream's guard against CI machines whose `whoami`
/// or `id` cannot name the current ids (`test_chown.rs:26-40`), kept as it is.
fn skipping_test_is_okay(result: &CmdResult, needle: &str) -> bool {
    if !result.succeeded() {
        println!("result.stdout = {}", result.stdout_str());
        println!("result.stderr = {}", result.stderr_str());
        if is_ci() && result.stderr_str().contains(needle) {
            println!("test skipped:");
            return true;
        }
        result.success();
    }
    false
}

#[cfg(any(target_os = "linux", target_os = "android", windows))]
const ROOT_GROUP: &str = "root";
#[cfg(not(any(target_os = "linux", target_os = "android", windows)))]
const ROOT_GROUP: &str = "wheel";

/// The current user's name, as upstream's tests get it: the external command, not the
/// environment (`gvnix_test` clears the environment, so `util::whoami()` would answer
/// `nobody`).
fn user_name(ts: &TestScenario) -> Option<String> {
    let result = ts.cmd("whoami").run();
    if skipping_test_is_okay(&result, "whoami: cannot find name for user ID") {
        return None;
    }
    let name = String::from(result.stdout_str().trim());
    assert!(!name.is_empty());
    Some(name)
}

/// `id -gn` / `id -ng`: the current primary group's name.
fn group_name(ts: &TestScenario, short: &str) -> Option<String> {
    let result = ts.cmd("id").arg(short).run();
    if skipping_test_is_okay(&result, "id: cannot find name for group ID") {
        return None;
    }
    let name = String::from(result.stdout_str().trim());
    assert!(!name.is_empty());
    Some(name)
}

fn ids(ts: &TestScenario, short: &str) -> Option<String> {
    let result = ts.cmd("id").arg(short).run();
    if skipping_test_is_okay(&result, "id: cannot find name for group ID") {
        return None;
    }
    Some(String::from(result.stdout_str().trim()))
}

// ---------------------------------------------------------------------------------
// The four look-up tests of upstream's `mod test_passgrp`, as behaviour of the binary.
// ---------------------------------------------------------------------------------

#[test]
fn test_usr2uid() {
    // gvnix: `uucore::entries::usr2uid("root") == 0` is what the reference reaches for
    // `chown root`: the id is used, so the call is refused by the system, not by the
    // parser (`invalid user` would be the other answer). Measured:
    // `cargo xtask gnu-run chown -- root f` → `changing ownership of 'f': Operation not
    // permitted`, status 1.
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    at.touch("f");
    ts.ucmd()
        .arg("root")
        .arg("f")
        .fails_with_code(1)
        .stderr_contains("changing ownership of 'f': Operation not permitted");
    // `usr2uid("88_888_888")` and `usr2uid("auserthatdoesntexist")` both fail: neither
    // is a name in the database, and neither is a number either (the underscore is not a
    // digit, so `userspec.c:169-174` refuses both) — the reference answers `invalid user`
    // for both, and so do we.
    ts.ucmd()
        .arg("88_888_888")
        .arg("f")
        .fails_with_code(1)
        .stderr_contains("chown: invalid user: ‘88_888_888’");
    ts.ucmd()
        .arg("auserthatdoesntexist")
        .arg("f")
        .fails_with_code(1)
        .stderr_contains("chown: invalid user: ‘auserthatdoesntexist’");
}

#[test]
fn test_grp2gid() {
    // gvnix: as in `test_usr2uid`, a name that resolves reaches the system call, and a
    // number is an id whether or not the group database knows it (`userspec.c:199-207`).
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    at.touch("f");
    ts.ucmd()
        .arg(format!(":{ROOT_GROUP}"))
        .arg("f")
        .fails_with_code(1)
        .stderr_contains("changing group of 'f': Operation not permitted");
    ts.ucmd()
        .arg(":88_888_888")
        .arg("f")
        .fails_with_code(1)
        .stderr_contains("chown: invalid group: ‘:88_888_888’");
    ts.ucmd()
        .arg(":agroupthatdoesntexist")
        .arg("f")
        .fails_with_code(1)
        .stderr_contains("chown: invalid group: ‘:agroupthatdoesntexist’");
}

#[test]
fn test_uid2usr() {
    // gvnix: `uid2usr(0) == "root"` is the `-v` report of a file that is root's. The
    // only such file an unprivileged test can reach is one the system owns; and
    // `uid2usr(88_888_888)` needs a file with an unknown owner, which only root can
    // make (card §7 pitfall 2), so that row is not ported — see UPSTREAM.md.
    let ts = TestScenario::new(util_name!());
    let md = match std::fs::metadata("/dev/null") {
        Ok(m) if m.uid() == 0 => m,
        _ => {
            println!("test skipped: /dev/null is not root's");
            return;
        }
    };
    let _ = md;
    ts.ucmd()
        .arg("-v")
        .arg("1000")
        .arg("/dev/null")
        .fails_with_code(1)
        .stdout_contains("failed to change ownership of '/dev/null' from root to 1000");
}

#[test]
fn test_gid2grp() {
    // gvnix: the group half of the same report. The `gid2grp(88_888_888)` row needs a
    // file with a group that is not in the database: not reachable unprivileged.
    let ts = TestScenario::new(util_name!());
    let md = match std::fs::metadata("/dev/null") {
        Ok(m) if m.gid() == 0 => m,
        _ => {
            println!("test skipped: /dev/null is not in the root group");
            return;
        }
    };
    let _ = md;
    ts.ucmd()
        .arg("-v")
        .arg(":1000")
        .arg("/dev/null")
        .fails_with_code(1)
        .stdout_contains("failed to change group of '/dev/null' from root to 1000");
}

// ---------------------------------------------------------------------------------
// Option and operand handling.
// ---------------------------------------------------------------------------------

#[test]
fn test_invalid_option() {
    // gvnix: `-w` is not in GNU's optstring `HLPRcfhv` (`chown.c:196`), so the run stops
    // at it; upstream's `-q` is not one either (`--quiet` has no short form).
    new_ucmd!()
        .arg("-w")
        .arg("-q")
        .arg("/")
        .fails_with_code(1)
        .stderr_contains("invalid option -- 'w'");
}

#[test]
fn test_invalid_arg() {
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}

// ---------------------------------------------------------------------------------
// The owner spec.
// ---------------------------------------------------------------------------------

#[test]
fn test_chown_only_owner() {
    // test chown username file.txt
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    let Some(name) = user_name(&scene) else {
        return;
    };

    let file1 = "test_chown_file1";
    at.touch(file1);

    // since only superuser can change owner, we have to change from ourself to ourself
    scene
        .ucmd()
        .arg(&name)
        .arg("--verbose")
        .arg(file1)
        .succeeds()
        .stdout_contains("retained as")
        .no_stderr();

    // try to change to another existing user, e.g. 'root'
    scene
        .ucmd()
        .arg("root")
        .arg("--verbose")
        .arg(file1)
        .fails()
        .stdout_contains("failed to change");
}

#[test]
fn test_chown_only_owner_colon() {
    // test chown username: file.txt
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    let Some(name) = user_name(&scene) else {
        return;
    };

    let file1 = "test_chown_file1";
    at.touch(file1);

    // gvnix: card §7 pitfall 1. `user:` takes that user's *login group* as well
    // (`userspec.c:180-189`), so the verbose line names both parts. Upstream's
    // `parse_spec` leaves the group alone; measured against the reference:
    // `chown -v ubuntu: f` → `ownership of 'f' retained as ubuntu:ubuntu`.
    scene
        .ucmd()
        .arg(format!("{name}:"))
        .arg("--verbose")
        .arg(file1)
        .succeeds()
        .stdout_only(format!(
            "ownership of '{file1}' retained as {name}:{name}\n"
        ));

    scene
        .ucmd()
        .arg(format!("{name}."))
        .arg("--verbose")
        .arg(file1)
        .succeeds()
        .stdout_contains("retained as")
        .stderr_contains("warning: '.' should be ':'");

    scene
        .ucmd()
        .arg("root:")
        .arg("--verbose")
        .arg(file1)
        .fails()
        .stdout_contains("failed to change");
}

#[test]
fn test_chown_dot_separator_warning() {
    // test that using '.' as separator emits a warning
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    let Some(name) = user_name(&scene) else {
        return;
    };

    let file1 = "test_chown_dot_warn";
    at.touch(file1);

    let Some(group) = group_name(&scene, "-gn") else {
        return;
    };

    // chown user. file should warn about '.' separator
    scene
        .ucmd()
        .arg(format!("{name}."))
        .arg(file1)
        .succeeds()
        .stderr_contains("warning: '.' should be ':'");

    // chown user.group file should warn AND apply both owner and group
    let result = scene
        .ucmd()
        .arg(format!("{name}.{group}"))
        .arg("--verbose")
        .arg(file1)
        .run();
    if skipping_test_is_okay(&result, "chown: invalid group:") {
        return;
    }
    result.stderr_contains("warning: '.' should be ':'");
    // "retained as" on Linux, "changed ownership" on BSDs (group inherited from parent dir)
    assert!(
        result.stdout_str().contains("retained as")
            || result.stdout_str().contains("changed ownership"),
        "expected verbose ownership output, got stdout={:?} stderr={:?}",
        result.stdout_str(),
        result.stderr_str()
    );

    // chown user: file should not warn
    scene
        .ucmd()
        .arg(format!("{name}:"))
        .arg(file1)
        .succeeds()
        .stderr_does_not_contain("warning");
}

#[test]
fn test_chown_only_colon() {
    // test chown : file.txt
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    let file1 = "test_chown_file1";
    at.touch(file1);

    // expected:
    // $ chown -v : file.txt 2>out_err ; echo $? ; cat out_err
    // ownership of 'file.txt' retained
    // 0
    // gvnix: that is the reference's answer, and ours; upstream expects `retained as`,
    // which is the text of a request that named something (`chown-core.c:189`). Measured:
    // `cargo xtask gnu-run chown -- -v : f` → `ownership of 'f' retained`, status 0.
    scene
        .ucmd()
        .arg(":")
        .arg("--verbose")
        .arg(file1)
        .succeeds()
        .stdout_only(format!("ownership of '{file1}' retained\n"))
        .no_stderr();

    // test chown : file.txt
    // expected:
    // $ chown -v :: file.txt 2>out_err ; echo $? ; cat out_err
    // 1
    // chown: invalid group: '::'
    scene
        .ucmd()
        .arg("::")
        .arg("--verbose")
        .arg(file1)
        .fails()
        .stderr_contains("invalid group: ‘::’");

    // gvnix: for `..` the reference names the *first* failed attempt, the whole spec as a
    // user (`userspec.c:262-263, 285`); upstream's parser reports the group. Measured:
    // `cargo xtask gnu-run chown -- .. f` → `chown: invalid user: ‘..’`.
    scene
        .ucmd()
        .arg("..")
        .arg("--verbose")
        .arg(file1)
        .fails()
        .stderr_contains("invalid user: ‘..’");
}

#[test]
fn test_chown_failed_stdout() {
    // test chown root file.txt
    //
    // upstream left this as a comment ("TODO: implement once output 'failed to change'
    // to stdout is fixed", `test_chown.rs:245-253`). The reference has always printed
    // it, and so do we: measured, `chown -v 0 f` gives
    // `chown: changing ownership of 'f': Operation not permitted` on stderr and
    // `failed to change ownership of 'f' from <me> to 0` on stdout, status 1.
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    let Some(name) = user_name(&scene) else {
        return;
    };
    let file1 = "test_chown_file1";
    at.touch(file1);
    scene
        .ucmd()
        .arg("root")
        .arg("--verbose")
        .arg(file1)
        .fails_with_code(1)
        .stderr_contains("changing ownership of 'test_chown_file1': Operation not permitted")
        .stdout_contains(format!(
            "failed to change ownership of 'test_chown_file1' from {name} to root"
        ));
}

#[test]
#[cfg(not(target_os = "openbsd"))]
fn test_chown_owner_group() {
    // test chown username:group file.txt
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    let Some(name) = user_name(&scene) else {
        return;
    };
    let Some(group) = group_name(&scene, "-gn") else {
        return;
    };

    let file1 = "test_chown_file1";
    at.touch(file1);

    let result = scene
        .ucmd()
        .arg(format!("{name}:{group}"))
        .arg("--verbose")
        .arg(file1)
        .run();
    if skipping_test_is_okay(&result, "chown: invalid group:") {
        return;
    }
    result.stdout_contains("retained as");

    scene
        .ucmd()
        .arg("root:root:root")
        .arg("--verbose")
        .arg(file1)
        .fails()
        .stderr_contains("invalid group");

    // gvnix: `invalid user`, for the same reason as in `test_chown_fail_id`: the dot is
    // only tried after the whole-spec look-up fails, and the message names that first
    // failure. Measured: `chown root.root.root f` →
    // `chown: invalid user: ‘root.root.root’`. (With a colon the group is what fails:
    // `chown root:root:root f` → `invalid group`, and that row is ported as written.)
    scene
        .ucmd()
        .arg("root.root.root")
        .arg("--verbose")
        .arg(file1)
        .fails()
        .stderr_contains("invalid user");

    scene
        .ucmd()
        .arg(format!("root:{ROOT_GROUP}"))
        .arg("--verbose")
        .arg(file1)
        .fails()
        .stdout_contains("failed to change");
}

#[test]
#[cfg(not(target_os = "openbsd"))]
fn test_chown_various_input() {
    // test chown username:group file.txt
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    let Some(name) = user_name(&scene) else {
        return;
    };
    let Some(group) = group_name(&scene, "-gn") else {
        return;
    };

    let file1 = "test_chown_file1";
    at.touch(file1);

    let result = scene
        .ucmd()
        .arg(format!("{name}:{group}"))
        .arg("--verbose")
        .arg(file1)
        .run();
    if skipping_test_is_okay(&result, "chown: invalid group:") {
        return;
    }
    result.stdout_contains("retained as");

    // check that username.groupname is understood
    let result = scene
        .ucmd()
        .arg(format!("{name}.{group}"))
        .arg("--verbose")
        .arg(file1)
        .run();
    if skipping_test_is_okay(&result, "chown: invalid group:") {
        return;
    }
    result.stdout_contains("retained as");

    // Fails as user.name doesn't exist in the CI but it is valid
    scene
        .ucmd()
        .arg("user.name:groupname")
        .arg("--verbose")
        .arg(file1)
        .fails()
        .stderr_contains("chown: invalid user: ‘user.name:groupname’");
}

#[test]
#[cfg(not(target_os = "openbsd"))]
fn test_chown_only_group() {
    // test chown :group file.txt
    let scene = TestScenario::new(util_name!());
    let Some(group) = group_name(&scene, "-gn") else {
        return;
    };
    let at = &scene.fixtures;
    let file1 = "test_chown_file1";
    at.touch(file1);

    let result = scene
        .ucmd()
        .arg(format!(":{group}"))
        .arg("--verbose")
        .arg(file1)
        .run();
    // gvnix: a *named* group with no owner still gets the ownership wording, because
    // `chown.c:294-299` sets the owner name to the empty string for it.
    result.stdout_contains("retained as");
    result.success();

    // FreeBSD user on CI is part of wheel group
    if group != ROOT_GROUP {
        scene
            .ucmd()
            .arg(format!(":{ROOT_GROUP}"))
            .arg("--verbose")
            .arg(file1)
            .fails()
            .stdout_contains("failed to change");
    }
}

#[test]
fn test_chown_only_user_id() {
    // test chown 1111 file.txt
    let scene = TestScenario::new(util_name!());
    let Some(user_id) = ids(&scene, "-u") else {
        return;
    };
    let at = &scene.fixtures;
    let file1 = "test_chown_file1";
    at.touch(file1);

    let result = scene.ucmd().arg(&user_id).arg("--verbose").arg(file1).run();
    if skipping_test_is_okay(&result, "invalid user") {
        // From the Logs: "Build (ubuntu-18.04, x86_64-unknown-linux-gnu, feat_os_unix, use-cross)"
        // stderr: "chown: invalid user: '1001'
        return;
    }
    result.stdout_contains("retained as");

    scene
        .ucmd()
        .arg("0")
        .arg("--verbose")
        .arg(file1)
        .fails()
        .stdout_contains("failed to change");
}

#[test]
fn test_chown_fail_id() {
    // test chown 1111. file.txt
    let scene = TestScenario::new(util_name!());
    let Some(user_id) = ids(&scene, "-u") else {
        return;
    };
    let at = &scene.fixtures;
    let file1 = "test_chown_file1";
    at.touch(file1);

    scene
        .ucmd()
        .arg(format!("{user_id}:"))
        .arg(file1)
        .fails()
        .stderr_contains("invalid spec");

    // gvnix: upstream expects `invalid spec` for `<id>.` as well. The reference reports
    // the *first* failed attempt, the whole spec as a user name
    // (`userspec.c:262-263, 285`); measured: `chown 1000. f` →
    // `chown: invalid user: ‘1000.’` (`1000:` with a colon *is* `invalid spec`).
    scene
        .ucmd()
        .arg(format!("{user_id}."))
        .arg(file1)
        .fails()
        .stderr_contains("invalid user");
}

/// Test for setting the owner to a user ID for a user that does not exist.
///
/// For example:
///
///     $ touch f && chown 12345 f
///
/// succeeds with exit status 0 and outputs nothing. The owner of the file is set to 12345,
/// even though no user with that ID exists.
///
/// This test must be run as root, because only the root user can transfer ownership of a
/// file.
#[test]
fn test_chown_only_user_id_nonexistent_user() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    at.touch("f");
    if let Ok(result) = run_ucmd_as_root(&ts, &["12345", "f"]) {
        result.success().no_output();
    } else {
        print!("Test skipped; requires root user");
    }
}

#[test]
#[cfg(not(target_os = "openbsd"))]
fn test_chown_only_group_id() {
    // test chown :1111 file.txt
    let scene = TestScenario::new(util_name!());
    let Some(group_id) = ids(&scene, "-g") else {
        return;
    };
    let at = &scene.fixtures;
    let file1 = "test_chown_file1";
    at.touch(file1);

    let result = scene
        .ucmd()
        .arg(format!(":{group_id}"))
        .arg("--verbose")
        .arg(file1)
        .run();
    if skipping_test_is_okay(&result, "chown: invalid group:") {
        // With mac into the CI, we can get this answer
        return;
    }
    // gvnix: a group asked for *as a number*, with no owner part, is the one request the
    // reference words as the group (`chown-core.c:157, 187`): measured,
    // `chown -v :1000 f` → `group of 'f' retained as ubuntu`. Upstream expects the
    // ownership wording for every group request.
    result.stdout_contains("retained as");

    // Apparently on CI "macos-latest, x86_64-apple-darwin, feat_os_unix" the process has
    // the rights to change from runner:staff to runner:wheel
    #[cfg(any(windows, all(unix, not(target_vendor = "apple"))))]
    // FreeBSD user on CI is part of wheel group
    if group_id != "0" {
        scene
            .ucmd()
            .arg(":0")
            .arg("--verbose")
            .arg(file1)
            .fails()
            .stdout_contains("failed to change");
    }
}

/// Test for setting the group to a group ID for a group that does not exist.
///
///     $ touch f && chown :12345 f
///
/// succeeds with exit status 0 and outputs nothing, even though no group with that ID
/// exists. This test must be run as root.
#[test]
fn test_chown_only_group_id_nonexistent_group() {
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    at.touch("f");
    if let Ok(result) = run_ucmd_as_root(&ts, &[":12345", "f"]) {
        result.success().no_output();
    } else {
        print!("Test skipped; requires root user");
    }
}

#[test]
#[cfg(not(target_os = "openbsd"))]
fn test_chown_owner_group_id() {
    // test chown 1111:1111 file.txt
    let scene = TestScenario::new(util_name!());
    let Some(user_id) = ids(&scene, "-u") else {
        return;
    };
    let Some(group_id) = ids(&scene, "-g") else {
        return;
    };
    let at = &scene.fixtures;
    let file1 = "test_chown_file1";
    at.touch(file1);

    let result = scene
        .ucmd()
        .arg(format!("{user_id}:{group_id}"))
        .arg("--verbose")
        .arg(file1)
        .run();
    if skipping_test_is_okay(&result, "invalid user") {
        return;
    }
    result.stdout_contains("retained as");

    let result = scene
        .ucmd()
        .arg(format!("{user_id}.{group_id}"))
        .arg("--verbose")
        .arg(file1)
        .run();
    if skipping_test_is_okay(&result, "invalid user") {
        return;
    }
    result.stdout_contains("retained as");

    scene
        .ucmd()
        .arg("0:0")
        .arg("--verbose")
        .arg(file1)
        .fails()
        .stdout_contains("failed to change");
}

#[test]
#[cfg(not(target_os = "openbsd"))]
fn test_chown_owner_group_mix() {
    // test chown 1111:group file.txt
    let scene = TestScenario::new(util_name!());
    let Some(user_id) = ids(&scene, "-u") else {
        return;
    };
    let Some(group) = group_name(&scene, "-gn") else {
        return;
    };
    let at = &scene.fixtures;
    let file1 = "test_chown_file1";
    at.touch(file1);

    let result = scene
        .ucmd()
        .arg(format!("{user_id}:{group}"))
        .arg("--verbose")
        .arg(file1)
        .run();
    result.stdout_contains("retained as");

    scene
        .ucmd()
        .arg(format!("0:{ROOT_GROUP}"))
        .arg("--verbose")
        .arg(file1)
        .fails()
        .stdout_contains("failed to change");
}

// ---------------------------------------------------------------------------------
// Walking.
// ---------------------------------------------------------------------------------

#[test]
fn test_chown_recursive() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    let Some(name) = user_name(&scene) else {
        return;
    };

    at.mkdir_all("a/b/c");
    at.mkdir("z");
    at.touch(at.plus_as_string("a/a"));
    at.touch(at.plus_as_string("a/b/b"));
    at.touch(at.plus_as_string("a/b/c/c"));
    at.touch(at.plus_as_string("z/y"));

    scene
        .ucmd()
        .arg("-R")
        .arg("--verbose")
        .arg(&name)
        .arg("a")
        .arg("z")
        .succeeds()
        .stdout_contains(format!("ownership of 'a/a' retained as {name}").as_str())
        .stdout_contains(format!("ownership of 'z/y' retained as {name}").as_str());
    // gvnix: the reference changes a directory *after* its contents (`chown-core.c:
    // 303-321`, the `FTS_D`/`FTS_DP` pair). Asserted here as well as in the golden
    // `chown-R`, because this is the order `chmod -R` does not have.
    let out = scene
        .ucmd()
        .arg("-Rv")
        .arg(&name)
        .arg("a/b")
        .succeeds()
        .stdout_move_str();
    let lines: Vec<&str> = out.lines().collect();
    let at_b = lines
        .iter()
        .rposition(|l| l.contains("'a/b'"))
        .expect("a/b is reported");
    let at_c = lines
        .iter()
        .position(|l| l.contains("'a/b/c"))
        .expect("a/b/c is reported");
    assert!(at_c < at_b, "contents before the directory: {lines:?}");
}

#[test]
fn test_root_preserve() {
    let scene = TestScenario::new(util_name!());
    let Some(name) = user_name(&scene) else {
        return;
    };

    scene
        .ucmd()
        .arg("--preserve-root")
        .arg("-R")
        .arg(&name)
        .arg("/")
        .fails()
        .stderr_contains("chown: it is dangerous to operate recursively on '/'");
    // gvnix: the second line of `ROOT_DEV_INO_WARN` (`lib/root-dev-ino.h:43`).
    scene
        .ucmd()
        .arg("--preserve-root")
        .arg("-R")
        .arg(&name)
        .arg("/")
        .fails()
        .stderr_contains("chown: use --no-preserve-root to override this failsafe");
}

#[cfg(any(target_os = "linux", target_os = "android"))]
#[test]
fn test_big_p() {
    // gvnix: `-R -P` on `/proc/self/cwd`: the walk stays physical, so the change of the
    // directory itself is attempted after the descent and refused.
    if !euid_is_root() {
        new_ucmd!()
            .arg("-RP")
            .arg("bin")
            .arg("/proc/self/cwd")
            .fails()
            .stderr_contains(
                // linux fails with "Operation not permitted"
                // because of insufficient permissions,
                // android fails with "Permission denied" because it can't resolve /proc
                "chown: changing ownership of '/proc/self/cwd': ",
            );
    }
}

/// The `rustix::process::geteuid().is_root()` of upstream's test, without a `rustix`
/// dependency (04 §1): `id -u` is what these tests already call.
fn euid_is_root() -> bool {
    std::process::Command::new("id")
        .arg("-u")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim() == "0")
        .unwrap_or(false)
}

#[test]
fn test_chown_file_notexisting() {
    // test chown username not_existing
    let scene = TestScenario::new(util_name!());
    let Some(name) = user_name(&scene) else {
        return;
    };

    scene
        .ucmd()
        .arg(&name)
        .arg("--verbose")
        .arg("not_existing")
        .fails()
        .stdout_contains(format!(
            "failed to change ownership of 'not_existing' to {name}"
        ));
    // gvnix: upstream left this commented out ("TODO: uncomment once message changed from
    // cannot dereference to cannot access", `test_chown.rs:748-749`). The reference says
    // `cannot access` (`chown-core.c:337-340`) and so do we.
    scene
        .ucmd()
        .arg(&name)
        .arg("--verbose")
        .arg("not_existing")
        .fails()
        .stderr_contains("cannot access 'not_existing': No such file or directory");
}

// ---------------------------------------------------------------------------------
// --from.
// ---------------------------------------------------------------------------------

#[test]
fn test_chown_no_change_to_user() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    let Some(name) = user_name(&scene) else {
        return;
    };

    for (i, from) in ["42", ":42", "42:42"].iter().enumerate() {
        let file = i.to_string();
        at.touch(&file);
        scene
            .ucmd()
            .arg("-v")
            .arg(format!("--from={from}"))
            .arg("43")
            .arg(&file)
            .succeeds()
            .stdout_only(format!("ownership of '{file}' retained as {name}\n"));
    }
}

#[test]
#[cfg(not(target_os = "openbsd"))]
fn test_chown_no_change_to_group() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    let Some(group) = group_name(&scene, "-ng") else {
        return;
    };

    for (i, from) in ["42", ":42", "42:42"].iter().enumerate() {
        let file = i.to_string();
        at.touch(&file);
        // gvnix: `:43` asks for the group and nothing else, and the reference words that
        // case as the group (`chown-core.c:157, 187`); upstream prints the ownership
        // wording. Measured: `chown -v --from=42 :43 f` →
        // `group of 'f' retained as <the file's group>`.
        scene
            .ucmd()
            .arg("-v")
            .arg(format!("--from={from}"))
            .arg(":43")
            .arg(&file)
            .succeeds()
            .stdout_only(format!("group of '{file}' retained as {group}\n"));
    }
}

#[test]
#[cfg(not(target_os = "openbsd"))]
fn test_chown_no_change_to_user_group() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    let Some(name) = user_name(&scene) else {
        return;
    };
    let Some(group) = group_name(&scene, "-ng") else {
        return;
    };

    for (i, from) in ["42", ":42", "42:42"].iter().enumerate() {
        let file = i.to_string();
        at.touch(&file);
        scene
            .ucmd()
            .arg("-v")
            .arg(format!("--from={from}"))
            .arg("43:43")
            .arg(&file)
            .succeeds()
            .stdout_only(format!(
                "ownership of '{file}' retained as {name}:{group}\n"
            ));
    }
}

// ---------------------------------------------------------------------------------
// --reference.
// ---------------------------------------------------------------------------------

#[test]
fn test_chown_reference_file() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.touch("a");
    at.touch("b");
    ucmd.arg("--verbose")
        .arg("--reference")
        .arg("a")
        .arg("b")
        .succeeds()
        .stdout_contains("ownership of 'b' retained as")
        .no_stderr();
    // gvnix: `--reference` names *both* parts, by the ids of the reference file
    // (`chown.c:282-283` → `uid_to_name`/`gid_to_name`); upstream's own text names them
    // as `u:g` in a different shape, and `chown-core.c:157` chooses the ownership wording
    // because both parts are asked for. Asserted in full so a partial pair cannot pass:
    // the reference file is ours, so the line is `retained as <name>:<group>`.
    let ts = TestScenario::new(util_name!());
    let Some(name) = user_name(&ts) else { return };
    let Some(group) = group_name(&ts, "-ng") else {
        return;
    };
    let (at, mut ucmd) = at_and_ucmd!();
    at.touch("a");
    at.touch("b");
    ucmd.arg("--verbose")
        .arg("--reference")
        .arg("a")
        .arg("b")
        .succeeds()
        .stdout_only(format!("ownership of 'b' retained as {name}:{group}\n"));
}

// ---------------------------------------------------------------------------------
// Symbolic links.
// ---------------------------------------------------------------------------------

#[test]
#[cfg(all(unix, not(target_os = "openbsd")))]
fn test_chown_no_dereference_symlink_to_dir() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    let Some(name) = user_name(&scene) else {
        return;
    };

    at.mkdir("dir");
    at.symlink_dir("dir", "link_to_dir");

    let link_meta_before = std::fs::symlink_metadata(at.plus("link_to_dir")).unwrap();
    let link_ctime_before = (link_meta_before.ctime(), link_meta_before.ctime_nsec());

    let dir_meta_before = std::fs::metadata(at.plus("dir")).unwrap();
    let dir_ctime_before = (dir_meta_before.ctime(), dir_meta_before.ctime_nsec());

    // gvnix: the kernel stamps ctime from its coarse clock (a tick of up to 10 ms), so a
    // chown in the same tick as the symlink's creation leaves ctime equal; wait past a tick
    // (ci-full on f90712a, parallel test binaries). The assertions are upstream's.
    std::thread::sleep(std::time::Duration::from_millis(20));

    scene
        .ucmd()
        .arg("--no-dereference")
        .arg(&name)
        .arg("link_to_dir")
        .succeeds();

    let link_meta_after = std::fs::symlink_metadata(at.plus("link_to_dir")).unwrap();
    let link_ctime_after = (link_meta_after.ctime(), link_meta_after.ctime_nsec());

    let dir_meta_after = std::fs::metadata(at.plus("dir")).unwrap();
    let dir_ctime_after = (dir_meta_after.ctime(), dir_meta_after.ctime_nsec());

    assert_ne!(
        link_ctime_before, link_ctime_after,
        "link's ctime should have advanced"
    );
    assert_eq!(
        dir_ctime_before, dir_ctime_after,
        "dir's ctime should not have changed"
    );
}

#[test]
fn test_chown_symlink_cycles() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    let Some(name) = user_name(&scene) else {
        return;
    };

    at.mkdir_all("a/b/c");
    at.symlink_dir("a", "a/b/c/d");

    let result = scene.ucmd().arg("-vRL").arg(&name).arg("a").run();

    // gvnix: only the non-Apple row of upstream's test is kept; the others expect a
    // different set of names on platforms whose `fts` is not this one. What we and the
    // reference agree on: `a/b/c/d` is a link to `a`, which is already on the path, so
    // the walk reports that entry once — as the directory its `stat` describes, changed
    // through the link — and does not descend (`chown-core.c:359-365`,
    // `lib/xfts.c:54-64`); and no cycle warning, because a cycle warning belongs to
    // `-P -R` (`cycle_warning_required`), which cannot meet one. A *relative* link back
    // to an ancestor has the same shape: golden `chown-R-L-cycle` records that one from
    // the reference.
    result
        .success()
        .stdout_contains(format!("ownership of 'a' retained as {name}").as_str())
        .stdout_contains(format!("ownership of 'a/b' retained as {name}").as_str())
        .stdout_contains(format!("ownership of 'a/b/c' retained as {name}").as_str())
        .stdout_contains(format!("ownership of 'a/b/c/d' retained as {name}").as_str())
        .stdout_does_not_contain("a/b/c/d/b")
        .stdout_does_not_contain("a/b/c/d/b/c")
        .stdout_does_not_contain("a/b/c/d/b/c/d");
}

#[test]
fn test_chown_symlink_two_links_same_dir() {
    // Two symlinks pointing at the same directory is NOT a cycle: neither link is
    // an ancestor of the other, so the target's contents must be visited through
    // *both* links. This guards the backtracking in the cycle detection against false
    // positives.
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    let Some(name) = user_name(&scene) else {
        return;
    };

    // cSpell:disable
    at.mkdir_all("base/realdir");
    at.touch("base/realdir/file");
    at.symlink_dir("base/realdir", "base/link1");
    at.symlink_dir("base/realdir", "base/link2");

    let result = scene.ucmd().arg("-vRL").arg(&name).arg("base").run();

    result
        .success()
        .stdout_contains(format!("ownership of 'base/realdir/file' retained as {name}").as_str())
        .stdout_contains(format!("ownership of 'base/link1/file' retained as {name}").as_str())
        .stdout_contains(format!("ownership of 'base/link2/file' retained as {name}").as_str());
    // cSpell:enable
}

#[cfg(target_os = "linux")]
#[test]
fn verbose_missing_file_write_error_is_reported_not_panic() {
    use std::fs::File;
    let dev_full = File::options().write(true).open("/dev/full").unwrap();
    let uid = std::process::Command::new("id")
        .arg("-u")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    new_ucmd!()
        .arg("--verbose")
        .arg(uid)
        .arg("does-not-exist")
        .set_stdout(dev_full)
        .fails_with_code(1)
        .stderr_contains("chown: write error: No space left on device");
}
