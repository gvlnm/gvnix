// upstream: tests/by-util/test_mkfifo.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2). Every test of that file appears
//! here under its upstream name, except the ones listed under "Excluded upstream tests" in
//! UPSTREAM.md with the reason.
//!
//! The ports are verbatim except for the imports (`uutests` → `gvnix_test`,
//! `uucore::fs::display_permissions` → the local helper below) and the places where
//! upstream's expectation is not the pinned GNU's. Each such place is marked `// gvnix:`
//! with the measured reference behaviour (`cargo xtask gnu-run mkfifo -- …`), and the
//! list is in UPSTREAM.md.
//!
//! Run with `cargo xtask uutils-tests mkfifo` (it sets `GVNIX_TEST_BIN` to a binary that
//! links every applet in the tree, which is what `TestScenario` runs as `mkfifo`).

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

#![allow(clippy::cast_sign_loss, clippy::cast_possible_truncation)]

// gvnix: `libc` is not a dev-dependency here (04 §1); `gvnix_test::nix::libc` is the
// re-export applets use (api-0.7), as in applets/ls/tests/uutils.rs:3579.
use gvnix_test::at_and_ucmd;
use gvnix_test::new_ucmd;
#[cfg(not(windows))]
use gvnix_test::nix::libc::mode_t;
#[allow(unused_imports)]
use gvnix_test::util::TestScenario;
#[allow(unused_imports)]
use gvnix_test::util_name;

// gvnix: `uucore::fs::display_permissions` is not a dependency (card §11). This is the
// same rendering: the file's type character (`p` for a FIFO, `-` otherwise, as uucore
// derives it from the metadata) then the nine permission bits. `test_mkfifo_permission_
// unchanged_when_failed` needs the `-`: it asserts an existing *regular* file keeps its
// bits after a failed creation.
fn display_permissions(md: &std::fs::Metadata) -> String {
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::{FileTypeExt, PermissionsExt};
        let mode = md.permissions().mode();
        let type_char = if md.file_type().is_fifo() { 'p' } else { '-' };
        let mut out = String::new();
        out.push(type_char);
        let tri = |shift: u32| {
            let r = if mode & (0o4 << shift) != 0 { 'r' } else { '-' };
            let w = if mode & (0o2 << shift) != 0 { 'w' } else { '-' };
            let x = if mode & (0o1 << shift) != 0 { 'x' } else { '-' };
            [r, w, x]
        };
        for c in tri(6).iter().chain(tri(3).iter()).chain(tri(0).iter()) {
            out.push(*c);
        }
        out
    }
    #[cfg(windows)]
    {
        let _ = md;
        String::new()
    }
}

#[test]
fn test_invalid_arg() {
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}

#[test]
fn test_create_fifo_missing_operand() {
    // gvnix: upstream's comment says "clap provided error message" and asserts only that
    // the command fails. The reference answers `mkfifo: missing operand` + the Try line,
    // exit 1 (measured, `cargo xtask gnu-run mkfifo`), which is what `parse()` produces;
    // recorded as `mkfifo-missing-operand`.
    new_ucmd!()
        .fails_with_code(1)
        .stderr_is("mkfifo: missing operand\nTry 'mkfifo --help' for more information.\n");
}

#[test]
fn test_create_one_fifo() {
    new_ucmd!().arg("abc").succeeds();
}

#[test]
fn test_create_one_fifo_with_invalid_mode() {
    new_ucmd!()
        .arg("abcd")
        .arg("-m")
        .arg("invalid")
        .fails()
        .stderr_contains("invalid mode");

    new_ucmd!()
        .arg("abcd")
        .arg("-m")
        .arg("0999")
        .fails()
        .stderr_contains("invalid mode");
}

#[test]
fn test_create_one_fifo_with_non_file_permission_mode() {
    // gvnix: the reference prints exactly one line and no Try line (measured, including
    // `-m 1999`, which the parser refuses as an invalid mode because it has a 9 digit);
    // our parse() refuses the special bits before `run()` starts, so nothing is made.
    new_ucmd!()
        .arg("abcd")
        .arg("-m")
        .arg("1777")
        .fails()
        .stderr_is("mkfifo: mode must specify only file permission bits\n");
    new_ucmd!()
        .arg("abcd")
        .arg("-m")
        .arg("1999")
        .fails()
        .stderr_contains("invalid mode");
}

#[test]
fn test_create_multiple_fifos() {
    new_ucmd!()
        .arg("abcde")
        .arg("def")
        .arg("sed")
        .arg("dum")
        .succeeds();
}

#[test]
fn test_create_one_fifo_with_mode() {
    new_ucmd!().arg("abcde").arg("-m600").succeeds();
}

#[test]
fn test_create_one_fifo_already_exists() {
    new_ucmd!()
        .arg("abcdef")
        .arg("abcdef")
        .fails()
        .stderr_is("mkfifo: cannot create fifo 'abcdef': File exists\n");
}

#[test]
fn test_create_fifo_with_mode_and_umask() {
    // gvnix: `libc::mode_t::from` → `gvnix_test::nix::libc::mode_t` (api-0.7), and
    // `display_permissions(&metadata, true)` → the local helper above. The exact-bit
    // assertions are the ones `src/run.rs::mode_is_exact_with_m` cannot make (it sees
    // the process umask only), and they are what the spec card §2's table promises.
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    let test_fifo_creation = |mode: &str, umask: u16, expected: &str| {
        scene
            .ucmd()
            .arg("-m")
            .arg(mode)
            .arg(format!("fifo_test_{mode}"))
            .umask(mode_t::from(umask))
            .succeeds();

        let metadata = std::fs::metadata(at.subdir.join(format!("fifo_test_{mode}"))).unwrap();
        let permissions = display_permissions(&metadata);
        assert_eq!(permissions, expected.to_string());
    };

    test_fifo_creation("734", 0o077, "prwx-wxr--"); // spell-checker:disable-line
    test_fifo_creation("706", 0o777, "prwx---rw-"); // spell-checker:disable-line
    test_fifo_creation("a=rwx", 0o022, "prwxrwxrwx"); // spell-checker:disable-line
    test_fifo_creation("a=rx", 0o022, "pr-xr-xr-x"); // spell-checker:disable-line
    test_fifo_creation("a=r", 0o022, "pr--r--r--"); // spell-checker:disable-line
    test_fifo_creation("=rwx", 0o022, "prwxr-xr-x"); // spell-checker:disable-line
    test_fifo_creation("u+w", 0o022, "prw-rw-rw-"); // spell-checker:disable-line
    test_fifo_creation("u-w", 0o022, "pr--rw-rw-"); // spell-checker:disable-line
    test_fifo_creation("u+x", 0o022, "prwxrw-rw-"); // spell-checker:disable-line
    test_fifo_creation("u-r,g-w,o+x", 0o022, "p-w-r--rwx"); // spell-checker:disable-line
    test_fifo_creation("a=rwx,o-w", 0o022, "prwxrwxr-x"); // spell-checker:disable-line
    test_fifo_creation("=rwx,o-w", 0o022, "prwxr-xr-x"); // spell-checker:disable-line
    test_fifo_creation("ug+rw,o+r", 0o022, "prw-rw-rw-"); // spell-checker:disable-line
    test_fifo_creation("u=rwx,g=rx,o=", 0o022, "prwxr-x---"); // spell-checker:disable-line
}

#[test]
fn test_create_fifo_with_umask() {
    // gvnix: the local `display_permissions` helper (see above). The default is `a=rw -
    // umask` and `mknod(2)` applies the umask itself, so no `set_mode` runs and these
    // two rows are the whole contract of spec card §7 pitfall 1.
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    let test_fifo_creation = |umask: u16, expected: &str| {
        scene
            .ucmd()
            .arg("fifo_test")
            .umask(mode_t::from(umask))
            .succeeds();

        let metadata = std::fs::metadata(at.subdir.join("fifo_test")).unwrap();
        let permissions = display_permissions(&metadata);
        assert_eq!(permissions, expected.to_string());
        at.remove("fifo_test");
    };

    test_fifo_creation(0o022, "prw-r--r--"); // spell-checker:disable-line
    test_fifo_creation(0o777, "p---------"); // spell-checker:disable-line
}

#[test]
fn test_create_fifo_permission_denied() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    let no_exec_dir = "owner_no_exec_dir";
    let named_pipe = "owner_no_exec_dir/mkfifo_err";

    at.mkdir(no_exec_dir);
    at.set_mode(no_exec_dir, 0o644);

    // The parent directory has no execute bit, so the kernel refuses to add
    // an entry to it (EACCES). mkfifo should surface that reason instead of
    // the old hardcoded "File exists".
    let err_msg = format!("mkfifo: cannot create fifo '{named_pipe}': Permission denied\n");

    scene
        .ucmd()
        .arg(named_pipe)
        .arg("-m")
        .arg("666")
        .fails()
        .stderr_is(err_msg.as_str());
}

// Excluded upstream tests (UPSTREAM.md): `test_mkfifo_selinux` and
// `test_mkfifo_selinux_invalid` are gated on upstream's `selinux` feature and need an
// SELinux kernel; `diagnostics::test_snippet_points_at_the_bad_operator` and
// `diagnostics::test_plain_message_when_stderr_is_a_pipe` are gated on upstream's
// `feat_diagnostics` feature. The plain message the second one expects is our wording
// everywhere (`invalid mode`, no caret): recorded as `mkfifo-bad-mode`.

#[test]
fn test_mkfifo_permission_unchanged_when_failed() {
    // gvnix: the local `display_permissions` helper (see above). A failed creation must
    // not change the existing file's bits, so `run()` only reaches `set_mode` after
    // `mknod` succeeded.
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;

    let file_name = "test_file";
    at.write(file_name, "content");
    at.set_mode(file_name, 0o600);

    let err_msg = format!("mkfifo: cannot create fifo '{file_name}': File exists\n");

    scene
        .ucmd()
        .arg(file_name)
        .arg("-m")
        .arg("666")
        .fails()
        .stderr_is(err_msg.as_str());
    let metadata = std::fs::metadata(at.subdir.join(file_name)).unwrap();
    let permissions = display_permissions(&metadata);
    let expected = "-rw-------";
    assert_eq!(permissions, expected.to_string());
}

// gvnix (not upstream): the mode of a FIFO created without `-m` is checked by
// test_create_fifo_with_umask above; the ones created with `-m` are exact, whatever the
// umask (test_create_fifo_with_mode_and_umask). These two rows pin what the spec card §7
// pitfall 2 measured against the reference image (umask 022).
#[test]
fn mkfifo_mode_exact_with_m_under_any_umask() {
    let scene = TestScenario::new(util_name!());
    let at = &scene.fixtures;
    for (mode, umask, expected) in [
        ("600", 0o022u16, "prw-------"),
        ("a=rw,u+x", 0o022, "prwxrw-rw-"),
        ("a=rw,u+x", 0o777, "prwxrw-rw-"),
        ("777", 0o022, "prwxrwxrwx"),
    ] {
        let name = format!("fifo_m_{mode}");
        scene
            .ucmd()
            .arg("-m")
            .arg(mode)
            .arg(&name)
            .umask(mode_t::from(umask))
            .succeeds();
        let metadata = std::fs::metadata(at.subdir.join(&name)).unwrap();
        assert_eq!(
            display_permissions(&metadata),
            expected.to_string(),
            "-m {mode}"
        );
        at.remove(&name);
    }
}

// gvnix (not upstream): the error quoting follows GNU's `quoteaf`, so a name with a `'`
// is printed in double quotes and a name with a newline in `$'…'` (measured; card §7
// pitfall 8). The golden suite records these from the reference (mkfifo-err-no-parent
// for the plain case); this pins the quoting rules themselves.
#[cfg(not(windows))]
#[test]
fn mkfifo_error_quoting_is_shell_escape_always() {
    use gvnix_test::at_and_ucmd;
    let (_at, mut ucmd) = at_and_ucmd!();
    let out = ucmd
        .arg("nodir/we'ird nodir4/x")
        .fails()
        .stderr_str()
        .to_string();
    assert_eq!(
        out,
        "mkfifo: cannot create fifo \"nodir/we'ird nodir4/x\": No such file or directory\n"
    );
    let (_at, mut ucmd) = at_and_ucmd!();
    let out = ucmd
        .arg("nl\nname nodir3/x")
        .fails()
        .stderr_str()
        .to_string();
    assert!(out.contains("'nl'$'\\n''name nodir3/x'"), "{out}");
}
