// upstream: tests/by-util/test_id.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2). Every test of that file appears
//! here under its upstream name, except the ones listed under "Excluded upstream tests" in
//! UPSTREAM.md with the reason. Run with `cargo xtask uutils-tests id`.
//!
//! The ports are verbatim except for the imports (`uutests` → `gvnix_test`) and the places
//! where upstream's expectation is not the pinned GNU's — each marked `// gvnix:` with the
//! measured reference behaviour (`cargo xtask gnu-run id -- …`), listed in UPSTREAM.md.
//! Two of upstream's rows ask for flags GNU does not have (`-A`, `-p`, `-P`); those rows
//! are dropped, the tests kept, and the drop recorded here and in UPSTREAM.md.
//!
//! These tests run against the *real* system (no `GVNIX_TEST_*` hooks) and compare with the
//! host's GNU `id` through `expected_result`, which is what makes them a differential test
//! of the same question the golden suite asks of the pinned container.

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

#![allow(clippy::too_many_lines)]

use gvnix_test::new_ucmd;
use gvnix_test::unwrap_or_return;
use gvnix_test::util::{
    CmdResult, TestScenario, check_coreutil_version, gnu_cmd_result, is_ci, whoami,
};
use gvnix_test::util_name;
use std::process::{Command, Stdio};

/// upstream's `expected_result`, in the reference container's locale. `gvnix_test` pins
/// `LC_ALL=C` for both sides (crates/gvnix-test/src/util.rs:111), and in the C locale GNU's
/// `quote()` writes an operand as `'x'` while a UTF-8 locale gives `‘x’` — which is what
/// `quote_name(.., QuoteStyle::Locale)` and the pinned container both produce
/// (tests/gnu-ref/Dockerfile sets `LC_ALL=C.UTF-8`). Asking for that locale here keeps the
/// comparison byte-for-byte instead of rewriting the reference's message.
fn expected_result(ts: &TestScenario, args: &[&str]) -> std::result::Result<CmdResult, String> {
    gnu_cmd_result(ts, args, &[("LC_ALL", "C.UTF-8")])
}

static VERSION_MIN_MULTIPLE_USERS: &str = "8.31"; // this feature was introduced in GNU's coreutils 8.31

#[test]
fn test_invalid_arg() {
    // `id.c:180-181` → `usage (EXIT_FAILURE)`: status 1, not 2 (04 §2's USAGE_EXIT).
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}

#[test]
fn test_id_ignore() {
    // `-a` is GNU's `case 'a': break` (`id.c:141-143`): accepted, and ignored.
    new_ucmd!().arg("-a").succeeds();
}

#[test]
#[allow(unused_mut)]
fn test_id_no_specified_user() {
    let ts = TestScenario::new(util_name!());
    let result = ts.ucmd().env("LC_ALL", "C.UTF-8").run();
    let exp_result = unwrap_or_return!(expected_result(&ts, &[]));
    let mut exp_stdout = exp_result.stdout_str().to_string();

    {
        // NOTE: strip 'context' part from exp_stdout if selinux not enabled:
        // example:
        // uid=1001(runner) gid=121(docker) groups=121(docker),4(adm),101(systemd-journal) \
        // context=unconfined_u:unconfined_r:unconfined_t:s0-s0:c0.c1023
        // gvnix: `-Z`/`context` is out of scope (spec card §3): `id` never prints a
        // security context, so whatever the host's GNU adds is stripped here rather than
        // guarded by a feature the pilot does not build.
        if let Some(context_offset) = exp_result.stdout_str().find(" context=") {
            exp_stdout.replace_range(context_offset..exp_stdout.len() - 1, "");
        }
    }

    result
        .stdout_is(exp_stdout)
        .stderr_is(exp_result.stderr_str())
        .code_is(exp_result.code());
}

#[test]
fn test_id_single_user() {
    let test_users = [&whoami()[..]];

    let ts = TestScenario::new(util_name!());
    let mut exp_result = unwrap_or_return!(expected_result(&ts, &test_users));
    ts.ucmd()
        .env("LC_ALL", "C.UTF-8")
        .args(&test_users)
        .run()
        .stdout_is(exp_result.stdout_str())
        .stderr_is(exp_result.stderr_str().replace(": Invalid argument", ""))
        .code_is(exp_result.code());

    // u/g/G z/n
    for opt in ["--user", "--group", "--groups"] {
        let mut args = vec![opt];
        args.extend_from_slice(&test_users);
        exp_result = unwrap_or_return!(expected_result(&ts, &args));
        ts.ucmd()
            .args(&args)
            .run()
            .stdout_is(exp_result.stdout_str())
            .stderr_is(exp_result.stderr_str().replace(": Invalid argument", ""))
            .code_is(exp_result.code());
        args.push("--zero");
        exp_result = unwrap_or_return!(expected_result(&ts, &args));
        ts.ucmd()
            .args(&args)
            .run()
            .stdout_is(exp_result.stdout_str())
            .stderr_is(exp_result.stderr_str().replace(": Invalid argument", ""))
            .code_is(exp_result.code());
        args.push("--name");
        exp_result = unwrap_or_return!(expected_result(&ts, &args));
        ts.ucmd()
            .args(&args)
            .run()
            .stdout_is(exp_result.stdout_str())
            .stderr_is(exp_result.stderr_str().replace(": Invalid argument", ""))
            .code_is(exp_result.code());
        args.pop();
        exp_result = unwrap_or_return!(expected_result(&ts, &args));
        ts.ucmd()
            .args(&args)
            .run()
            .stdout_is(exp_result.stdout_str())
            .stderr_is(exp_result.stderr_str().replace(": Invalid argument", ""))
            .code_is(exp_result.code());
    }
}

#[test]
fn test_id_single_user_non_existing() {
    let args = &["hopefully_non_existing_username"];
    let ts = TestScenario::new(util_name!());
    let result = ts.ucmd().env("LC_ALL", "C.UTF-8").args(args).run();
    let exp_result = unwrap_or_return!(expected_result(&ts, args));

    // It is unknown why on macOS (and possibly others?) `id` adds "Invalid argument".
    // coreutils 8.32: $ LC_ALL=C id foobar
    // macOS: stderr: "id: 'foobar': no such user: Invalid argument"
    // linux: stderr: "id: 'foobar': no such user"
    result
        .stdout_is(exp_result.stdout_str())
        .stderr_is(exp_result.stderr_str().replace(": Invalid argument", ""))
        .code_is(exp_result.code());
}

#[test]
fn test_id_name() {
    let ts = TestScenario::new(util_name!());
    for opt in ["--user", "--group", "--groups"] {
        let args = [opt, "--name"];
        let result = ts.ucmd().args(&args).run();
        let exp_result = unwrap_or_return!(expected_result(&ts, &args));
        result
            .stdout_is(exp_result.stdout_str())
            .stderr_is(exp_result.stderr_str())
            .code_is(exp_result.code());

        if opt == "--user" {
            assert_eq!(result.stdout_str().trim_end(), whoami());
        }
    }
}

#[test]
fn test_id_real() {
    let ts = TestScenario::new(util_name!());
    for opt in ["--user", "--group", "--groups"] {
        let args = [opt, "--real"];
        let result = ts.ucmd().args(&args).run();
        let exp_result = unwrap_or_return!(expected_result(&ts, &args));
        result
            .stdout_is(exp_result.stdout_str())
            .stderr_is(exp_result.stderr_str())
            .code_is(exp_result.code());
    }
}

#[test]
fn test_id_groups_ordering() {
    // `groups=` is headed by the effective gid and `-G` by the real gid, so the
    // two forms list the same set in a different order. Only observable when the
    // real and effective gids differ, which needs a setgid wrapper, but the
    // set and the `-r`-independence of `-G` hold either way.
    let ts = TestScenario::new(util_name!());

    let groups = ts.ucmd().arg("-G").succeeds().stdout_move_str();
    let mut from_flag: Vec<&str> = groups.split_whitespace().collect();
    assert!(!from_flag.is_empty());

    // `-G` heads with the real gid
    let rgid = ts.ucmd().args(&["-g", "-r"]).succeeds().stdout_move_str();
    assert_eq!(from_flag[0], rgid.trim_end());

    let default = ts.ucmd().succeeds().stdout_move_str();
    let field = default.split(" groups=").nth(1).unwrap();
    let mut from_default: Vec<&str> = field
        .split(&[' ', '\n'][..])
        .next()
        .unwrap()
        .split(',')
        .map(|g| g.split('(').next().unwrap())
        .collect();

    from_flag.sort_unstable();
    from_default.sort_unstable();
    assert_eq!(from_flag, from_default);

    // `-r` does not affect `-G`, matching GNU
    ts.ucmd().args(&["-G", "-r"]).succeeds().stdout_is(&groups);
}

#[test]
fn test_id_multiple_users() {
    unwrap_or_return!(check_coreutil_version(
        util_name!(),
        VERSION_MIN_MULTIPLE_USERS
    ));

    // Typical users commonly found on Unix systems.
    let test_users = ["root", "man", "postfix", "sshd", &whoami()];

    let ts = TestScenario::new(util_name!());
    let mut exp_result = unwrap_or_return!(expected_result(&ts, &test_users));
    ts.ucmd()
        .env("LC_ALL", "C.UTF-8")
        .args(&test_users)
        .run()
        .stdout_is(exp_result.stdout_str())
        .stderr_is(exp_result.stderr_str().replace(": Invalid argument", ""))
        .code_is(exp_result.code());

    // u/g/G z/n
    for opt in ["--user", "--group", "--groups"] {
        let mut args = vec![opt];
        args.extend_from_slice(&test_users);
        exp_result = unwrap_or_return!(expected_result(&ts, &args));
        ts.ucmd()
            .args(&args)
            .run()
            .stdout_is(exp_result.stdout_str())
            .stderr_is(exp_result.stderr_str().replace(": Invalid argument", ""))
            .code_is(exp_result.code());
        args.push("--zero");
        exp_result = unwrap_or_return!(expected_result(&ts, &args));
        ts.ucmd()
            .args(&args)
            .run()
            .stdout_is(exp_result.stdout_str())
            .stderr_is(exp_result.stderr_str().replace(": Invalid argument", ""))
            .code_is(exp_result.code());
        args.push("--name");
        exp_result = unwrap_or_return!(expected_result(&ts, &args));
        ts.ucmd()
            .args(&args)
            .run()
            .stdout_is(exp_result.stdout_str())
            .stderr_is(exp_result.stderr_str().replace(": Invalid argument", ""))
            .code_is(exp_result.code());
        args.pop();
        exp_result = unwrap_or_return!(expected_result(&ts, &args));
        ts.ucmd()
            .args(&args)
            .run()
            .stdout_is(exp_result.stdout_str())
            .stderr_is(exp_result.stderr_str().replace(": Invalid argument", ""))
            .code_is(exp_result.code());
    }
}

#[test]
fn test_id_multiple_users_non_existing() {
    unwrap_or_return!(check_coreutil_version(
        util_name!(),
        VERSION_MIN_MULTIPLE_USERS
    ));

    let test_users = [
        "root",
        "hopefully_non_existing_username1",
        &whoami(),
        "man",
        "hopefully_non_existing_username2",
        "hopefully_non_existing_username3",
        "postfix",
        "sshd",
        "hopefully_non_existing_username4",
        &whoami(),
    ];

    let ts = TestScenario::new(util_name!());
    let mut exp_result = unwrap_or_return!(expected_result(&ts, &test_users));
    ts.ucmd()
        .env("LC_ALL", "C.UTF-8")
        .args(&test_users)
        .run()
        .stdout_is(exp_result.stdout_str())
        .stderr_is(exp_result.stderr_str().replace(": Invalid argument", ""))
        .code_is(exp_result.code());

    // u/g/G z/n
    for opt in ["--user", "--group", "--groups"] {
        let mut args = vec![opt];
        args.extend_from_slice(&test_users);
        exp_result = unwrap_or_return!(expected_result(&ts, &args));
        ts.ucmd()
            .args(&args)
            .run()
            .stdout_is(exp_result.stdout_str())
            .stderr_is(exp_result.stderr_str().replace(": Invalid argument", ""))
            .code_is(exp_result.code());
        args.push("--zero");
        exp_result = unwrap_or_return!(expected_result(&ts, &args));
        ts.ucmd()
            .args(&args)
            .run()
            .stdout_is(exp_result.stdout_str())
            .stderr_is(exp_result.stderr_str().replace(": Invalid argument", ""))
            .code_is(exp_result.code());
        args.push("--name");
        exp_result = unwrap_or_return!(expected_result(&ts, &args));
        ts.ucmd()
            .args(&args)
            .run()
            .stdout_is(exp_result.stdout_str())
            .stderr_is(exp_result.stderr_str().replace(": Invalid argument", ""))
            .code_is(exp_result.code());
        args.pop();
        exp_result = unwrap_or_return!(expected_result(&ts, &args));
        ts.ucmd()
            .args(&args)
            .run()
            .stdout_is(exp_result.stdout_str())
            .stderr_is(exp_result.stderr_str().replace(": Invalid argument", ""))
            .code_is(exp_result.code());
    }
}

#[test]
fn test_id_name_or_real_with_default_format() {
    // gvnix: the reference's words, not upstream's. Measured:
    // `cargo xtask gnu-run id -- -n` → `id: cannot print only names or real IDs in
    // default format` (`id.c:199-201`), and `error (EXIT_FAILURE, 0, …)` prints no "Try
    // 'id --help'" line (`id.c:88-92` is reached only by `usage`).
    for flag in ["-n", "--name", "-r", "--real"] {
        new_ucmd!()
            .arg(flag)
            .fails_with_code(1)
            .stderr_only("id: cannot print only names or real IDs in default format\n");
    }
}

#[test]
fn test_id_default_format() {
    let ts = TestScenario::new(util_name!());
    for opt1 in ["--name", "--real"] {
        for opt2 in ["--user", "--group", "--groups"] {
            // u/g/G n/r
            let args = [opt2, opt1];
            let result = ts.ucmd().args(&args).run();
            let exp_result = unwrap_or_return!(expected_result(&ts, &args));
            result
                .stdout_is(exp_result.stdout_str())
                .stderr_is(exp_result.stderr_str())
                .code_is(exp_result.code());
        }
    }
    for opt2 in ["--user", "--group", "--groups"] {
        // u/g/G
        let args = [opt2];
        ts.ucmd()
            .args(&args)
            .succeeds()
            .stdout_only(unwrap_or_return!(expected_result(&ts, &args)).stdout_str());
        let args = [opt2, opt2];
        ts.ucmd()
            .args(&args)
            .succeeds()
            .stdout_only(unwrap_or_return!(expected_result(&ts, &args)).stdout_str());
    }
    // gvnix: added row, from the reference's `id.c:191-192`. Upstream answers this with
    // clap's `cannot be used with` text for its `conflicts_with` graph; the pinned GNU
    // says its own sentence, with status 1 and no "Try" line (measured).
    let cases: Vec<&[&str]> = vec![&["--user", "--group"], &["-ug"], &["-g", "--groups"]];
    for args in cases {
        new_ucmd!()
            .args(args)
            .fails_with_code(1)
            .stderr_only("id: cannot print \"only\" of more than one choice\n");
    }
}

#[test]
fn test_id_zero_with_default_format() {
    for z_flag in ["-z", "--zero"] {
        new_ucmd!()
            .arg(z_flag)
            .fails_with_code(1)
            .stderr_only("id: option --zero not permitted in default format\n");
    }
}

#[test]
fn test_id_zero_with_name_or_real() {
    for z_flag in ["-z", "--zero"] {
        for flag in ["-n", "--name", "-r", "--real"] {
            // gvnix: GNU's message, as in `test_id_name_or_real_with_default_format`.
            new_ucmd!()
                .args(&[z_flag, flag])
                .fails_with_code(1)
                .stderr_only("id: cannot print only names or real IDs in default format\n");
        }
    }
}

#[test]
fn test_id_zero() {
    let ts = TestScenario::new(util_name!());
    for z_flag in ["-z", "--zero"] {
        for opt1 in ["--name", "--real"] {
            for opt2 in ["--user", "--group", "--groups"] {
                // u/g/G n/r z
                let args = [opt2, z_flag, opt1];
                let result = ts.ucmd().args(&args).run();
                let exp_result = unwrap_or_return!(expected_result(&ts, &args));
                result
                    .stdout_is(exp_result.stdout_str())
                    .stderr_is(exp_result.stderr_str())
                    .code_is(exp_result.code());
            }
        }
        for opt2 in ["--user", "--group", "--groups"] {
            // u/g/G z
            let args = [opt2, z_flag];
            ts.ucmd()
                .args(&args)
                .succeeds()
                .stdout_only(unwrap_or_return!(expected_result(&ts, &args)).stdout_str());
        }
    }
}

#[test]
fn test_id_no_specified_user_posixly() {
    // Test id output without security context
    //
    // gvnix: `POSIXLY_CORRECT` is what makes the reference leave its `context=` part out
    // (`id.c:212-214`); this applet has no context to leave out (card §3), so the
    // assertion that matters here is the same one upstream makes, and the SELinux half of
    // the test is not compiled in this tree.
    let ts = TestScenario::new(util_name!());
    let result = ts.ucmd().env("POSIXLY_CORRECT", "1").run();
    assert!(!result.stdout_str().contains("context="));
    if !is_ci() {
        result.success();
    }
}

/// This test requires user with username 200 on system
#[test]
#[cfg(unix)]
fn test_id_digital_username() {
    match Command::new("id")
        .arg("200")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
    {
        Ok(ret) if ret.success() => {}
        Ok(_) => {
            println!("Test skipped; requires user with username 200 on system");
            return;
        }
        Err(e) => {
            println!("failed to run id command: {e}");
            return;
        }
    }

    new_ucmd!().arg("200").succeeds();
}
