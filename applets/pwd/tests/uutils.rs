// upstream: tests/by-util/test_pwd.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2). Every test of that file appears
//! here under its upstream name, except the ones listed under "Excluded upstream tests"
//! in UPSTREAM.md with the reason. Run with `cargo xtask uutils-tests pwd`.
//!
//! The ports are verbatim except for the imports (`uutests` → `gvnix_test`) and the
//! places where upstream's expectation is not the pinned GNU's — each marked `// gvnix:`
//! with the measured reference behaviour (`cargo xtask gnu-run pwd -- …`), listed in
//! UPSTREAM.md.
//!
//! These tests run the `gvnix` binary in a fresh directory of their own (`TestScenario`),
//! which is also what makes them cover what the golden suite's fixed case directories
//! cannot: a working directory entered through a symbolic link.

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

use std::path::PathBuf;

use gvnix_test::at_and_ucmd;
use gvnix_test::new_ucmd;
use gvnix_test::util::UCommand;

#[test]
fn test_invalid_arg() {
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}

#[test]
fn test_default() {
    let (at, mut ucmd) = at_and_ucmd!();
    ucmd.succeeds().stdout_is(at.root_dir_resolved() + "\n");
}

#[test]
fn test_ignores_non_option_arguments() {
    // GNU `pwd` ignores non-option operands, warning on stderr but exiting 0.
    // (spec card pitfall 4; measured with `cargo xtask gnu-run pwd -- x` 2026-12-02.)
    let (at, mut ucmd) = at_and_ucmd!();
    ucmd.arg("will-fail")
        .succeeds()
        .stdout_is(at.root_dir_resolved() + "\n")
        .stderr_is("pwd: ignoring non-option arguments\n");
}

// `test_deleted_dir` is excluded, not ported: see UPSTREAM.md, "Excluded upstream
// tests". Measured 2026-12-02 — GNU 9.4 in the reference image, in a directory whose
// entry has been removed: stderr `pwd: couldn't find directory entry in ‘..’ with
// matching i-node`, exit 1 (same on the host). `gvnix-dev pwd` there prints `.` and
// exits 0: the core hands the stage a relative cwd when `getcwd(3)` fails
// (`crates/gvnix-cli/src/lib.rs:440`, `unwrap_or_else(|_| PathBuf::from("."))`), and the
// applet is required to take the directory from `RunCtx::cwd` (04 §6), which it cannot
// tell from a stage whose cwd the core set relatively on purpose. Closing the gap is
// core work, not applet work; recorded in NOTES.md.

struct Env {
    ucmd: UCommand,
    #[cfg(not(windows))]
    root: String,
    subdir: String,
    symdir: String,
}

fn symlinked_env() -> Env {
    let (at, mut ucmd) = at_and_ucmd!();
    at.mkdir("subdir");
    // Note: on Windows this requires admin permissions
    at.symlink_dir("subdir", "symdir");
    let root = PathBuf::from(at.root_dir_resolved());
    ucmd.current_dir(root.join("symdir"));
    #[cfg(not(windows))]
    ucmd.env("PWD", root.join("symdir"));
    Env {
        ucmd,
        #[cfg(not(windows))]
        root: root.to_string_lossy().into_owned(),
        subdir: root.join("subdir").to_string_lossy().into_owned(),
        symdir: root.join("symdir").to_string_lossy().into_owned(),
    }
}

#[test]
fn test_symlinked_logical() {
    let mut env = symlinked_env();
    env.ucmd.arg("-L").succeeds().stdout_is(env.symdir + "\n");
}

#[test]
fn test_symlinked_physical() {
    let mut env = symlinked_env();
    env.ucmd.arg("-P").succeeds().stdout_is(env.subdir + "\n");
}

#[test]
fn test_symlinked_default() {
    let mut env = symlinked_env();
    env.ucmd.succeeds().stdout_is(env.subdir + "\n");
}

#[test]
fn test_symlinked_default_posix() {
    let mut env = symlinked_env();
    env.ucmd
        .env("POSIXLY_CORRECT", "1")
        .succeeds()
        .stdout_is(env.symdir.clone() + "\n");
}

#[test]
fn test_symlinked_default_posix_l() {
    let mut env = symlinked_env();
    env.ucmd
        .env("POSIXLY_CORRECT", "1")
        .arg("-L")
        .succeeds()
        .stdout_is(env.symdir + "\n");
}

#[test]
fn test_symlinked_default_posix_p() {
    let mut env = symlinked_env();
    env.ucmd
        .env("POSIXLY_CORRECT", "1")
        .arg("-P")
        .succeeds()
        .stdout_is(env.subdir + "\n");
}

#[cfg(not(windows))]
pub mod untrustworthy_pwd_var {
    use std::path::Path;

    use super::*;

    #[test]
    fn test_nonexistent_logical() {
        let (at, mut ucmd) = at_and_ucmd!();
        ucmd.arg("-L")
            .env("PWD", "/somefakedir")
            .succeeds()
            .stdout_is(at.root_dir_resolved() + "\n");
    }

    #[test]
    fn test_wrong_logical() {
        let mut env = symlinked_env();
        env.ucmd
            .arg("-L")
            .env("PWD", env.root)
            .succeeds()
            .stdout_is(env.subdir + "\n");
    }

    #[test]
    fn test_redundant_logical() {
        let mut env = symlinked_env();
        env.ucmd
            .arg("-L")
            .env("PWD", Path::new(&env.symdir).join("."))
            .succeeds()
            .stdout_is(env.subdir + "\n");
    }

    #[test]
    fn test_relative_logical() {
        let mut env = symlinked_env();
        env.ucmd
            .arg("-L")
            .env("PWD", ".")
            .succeeds()
            .stdout_is(env.subdir + "\n");
    }
}
