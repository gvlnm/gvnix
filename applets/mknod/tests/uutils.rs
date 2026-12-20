// upstream: tests/by-util/test_mknod.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2). Every test of that file appears
//! here under its upstream name, except the ones listed under "Excluded upstream tests"
//! in UPSTREAM.md with the reason.
//!
//! The ports are verbatim except for the imports (`uutests` → `gvnix_test`) and the
//! places where upstream's expectation is not the pinned GNU's (upstream asserts clap's
//! messages; GNU's wording wins — card §1.1). Each such place is marked `// gvnix:` with
//! the measured reference behaviour (`cargo xtask gnu-run mknod -- …`), and the list is
//! in UPSTREAM.md.
//!
//! Run with `cargo xtask uutils-tests mknod` (it sets `GVNIX_TEST_BIN` to a binary that
//! links every applet in the tree, which is what `TestScenario` runs as `mknod`).

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

#![allow(clippy::cast_sign_loss, clippy::cast_possible_truncation)]

use gvnix_test::new_ucmd;
use gvnix_test::util::TestScenario;
use gvnix_test::util_name;

/// Reject 2^32+1 major/minor device number
#[test]
fn test_mknod_overflow_major_minor() {
    // gvnix: upstream asserts clap's `invalid value '4294967296'`; GNU's wording is
    // `mknod: invalid major device number ‘4294967296’`, exit 1, no Try line (measured,
    // `cargo xtask gnu-run mknod -- x c 4294967296 1`), which is what `parse()` produces.
    new_ucmd!()
        .arg("lg32")
        .arg("c")
        .arg("4294967296")
        .arg("1")
        .fails_with_code(1)
        .no_stdout()
        .stderr_is("mknod: invalid major device number ‘4294967296’\n");
}

#[test]
fn test_mknod_invalid_arg() {
    // gvnix: the unknown long option is refused by clap before `parse()`; only the exit
    // code is compared (the wording of an unknown option is ours, as in mkfifo's
    // `test_invalid_arg`).
    new_ucmd!().arg("--foo").fails_with_code(1);
}

#[test]
fn test_mknod_help() {
    new_ucmd!()
        .arg("--help")
        .succeeds()
        .no_stderr()
        .stdout_contains("Usage:");
}

#[test]
fn test_mknod_version() {
    assert!(
        new_ucmd!()
            .arg("--version")
            .succeeds()
            .no_stderr()
            .stdout_str()
            .starts_with("mknod")
    );
}

#[test]
fn test_mknod_fifo_default_writable() {
    let ts = TestScenario::new(util_name!());
    ts.ucmd().arg("test_file").arg("p").succeeds();
    assert!(ts.fixtures.is_fifo("test_file"));
    assert!(!ts.fixtures.metadata("test_file").permissions().readonly());
}

#[test]
fn test_mknod_fifo_mnemonic_usage() {
    let ts = TestScenario::new(util_name!());
    ts.ucmd().arg("test_file").arg("pipe").succeeds();
    assert!(ts.fixtures.is_fifo("test_file"));
}

#[test]
fn test_mknod_fifo_read_only() {
    let ts = TestScenario::new(util_name!());
    ts.ucmd()
        .arg("-m")
        .arg("a=r")
        .arg("test_file")
        .arg("p")
        .succeeds();
    assert!(ts.fixtures.is_fifo("test_file"));
    assert!(ts.fixtures.metadata("test_file").permissions().readonly());
}

#[test]
fn test_mknod_fifo_invalid_extra_operand() {
    new_ucmd!()
        .arg("test_file")
        .arg("p")
        .arg("1")
        .arg("2")
        .fails()
        .stderr_contains("Fifos do not have major and minor device numbers");
}

#[test]
fn test_mknod_character_device_requires_major_and_minor() {
    new_ucmd!()
        .arg("test_file")
        .arg("c")
        .fails_with_code(1)
        .stderr_contains("Special files require major and minor device numbers.");
    // gvnix: GNU prints only `mknod: missing operand after ‘1’` for `NAME c 1` — no
    // "Special files" line (measured, card §7 pitfall 4).
    new_ucmd!()
        .arg("test_file")
        .arg("c")
        .arg("1")
        .fails_with_code(1)
        .stderr_is("mknod: missing operand after ‘1’\nTry 'mknod --help' for more information.\n");
    // gvnix: upstream asserts clap's `invalid value 'c'`; GNU's wording is
    // `mknod: invalid minor device number ‘c’` / `… major …` (measured).
    new_ucmd!()
        .arg("test_file")
        .arg("c")
        .arg("1")
        .arg("c")
        .fails()
        .stderr_is("mknod: invalid minor device number ‘c’\n");
    new_ucmd!()
        .arg("test_file")
        .arg("c")
        .arg("c")
        .arg("1")
        .fails()
        .stderr_is("mknod: invalid major device number ‘c’\n");
}

#[test]
fn test_mknod_invalid_mode() {
    new_ucmd!()
        .arg("--mode")
        .arg("rw")
        .arg("test_file")
        .arg("p")
        .fails()
        .no_stdout()
        .code_is(1)
        .stderr_is("mknod: invalid mode\n");
}

#[test]
fn test_mknod_mode_comma_separated() {
    let ts = TestScenario::new(util_name!());
    ts.ucmd()
        .arg("-m")
        .arg("u=rwx,g=rx,o=")
        .arg("test_file")
        .arg("p")
        .succeeds();
    assert!(ts.fixtures.is_fifo("test_file"));
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(
        ts.fixtures.metadata("test_file").permissions().mode() & 0o777,
        0o750
    );
}

// Excluded upstream tests (UPSTREAM.md):
//  - test_mknod_mode_permissions — needs root (`mknod NAME c 1 3` refuses unprivileged
//    with EPERM); upstream itself skips it when `run_ucmd_as_root` fails.
//  - test_mknod_selinux, test_mknod_selinux_invalid, test_mknod_selinux_invalid_cleanup
//    — gated on upstream's `selinux` feature; `-Z`/`--context` are out of scope (card
//    §3) and refused by `parse()`.
//  - diagnostics::test_snippet_points_at_the_bad_operator and
//    diagnostics::test_plain_message_when_stderr_is_a_pipe — gated on upstream's
//    `feat_diagnostics`. The plain message the second one expects is our wording
//    everywhere (`mknod: invalid mode`, no caret): recorded as `mknod-bad-mode`.

#[test]
fn test_mknod_fifo_permission_unchanged_when_failed() {
    // gvnix (not upstream): a failed creation must not touch the existing file, so
    // `run()` only reaches `set_mode` after `mknod` succeeded — the analogue of mkfifo's
    // test_mkfifo_permission_unchanged_when_failed, with mknod's bare-name error text
    // (card §7 pitfall 2).
    let ts = TestScenario::new(util_name!());
    let at = &ts.fixtures;
    at.write("test_file", "content");
    use std::os::unix::fs::PermissionsExt;
    at.set_mode("test_file", 0o600);

    ts.ucmd()
        .arg("test_file")
        .arg("-m")
        .arg("666")
        .arg("p")
        .fails()
        .stderr_is("mknod: test_file: File exists\n");
    let md = std::fs::metadata(at.subdir.join("test_file")).unwrap();
    assert_eq!(md.permissions().mode() & 0o777, 0o600);
}

// gvnix (not upstream): the system errors print the node through GNU's `quotef` — shell
// quoting, wrapped only when the name needs it (card §7 pitfall 7). Same shape as
// mkfifo's `mkfifo_error_quoting_is_shell_escape_always`, but mknod's message does not
// say "cannot create fifo": it is `mknod: <quoted>: <strerror>`.
#[test]
fn mknod_system_error_names_the_node_bare() {
    let ts = TestScenario::new(util_name!());
    // a parent that does not exist: the operand is quoted because of its space and the
    // embedded `'` stays as it is (GNU's `quotef`, measured: `"nodir/we'ird nodir4/x"`)
    let out = ts
        .ucmd()
        .arg("nodir/we'ird nodir4/x")
        .arg("p")
        .fails()
        .stderr_str()
        .to_string();
    assert_eq!(
        out,
        "mknod: \"nodir/we'ird nodir4/x\": No such file or directory\n"
    );
    // a newline in the name is the `$'\n'` shell form (measured)
    let out = ts
        .ucmd()
        .arg("nl\nname nodir4/x")
        .arg("p")
        .fails()
        .stderr_str()
        .to_string();
    assert!(out.contains("'nl'$'\\n''name nodir4/x'"), "{out}");
}
