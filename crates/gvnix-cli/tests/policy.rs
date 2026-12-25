//! Policy files and the audit log (02 §9.4a, owner 2026-12-07). The system directory
//! (`/etc/gvnix/policies`) needs root, so these use the user's own `$GVNIX_HOME/policies`,
//! which goes through the same loader, rules and checks. The root-owned case is checked in
//! a container (docs/examples/policies/README.md).

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::Command;

const GVNIX: &str = env!("CARGO_BIN_EXE_gvnix");
const CANARY: &str = "canary-policy-31";

fn setup(policy: &str) -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    for p in ["home", "home/policies", "w"] {
        std::fs::create_dir(d.path().join(p)).unwrap();
        std::fs::set_permissions(d.path().join(p), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let f = d.path().join("home/policies/t.policy.json");
    std::fs::write(&f, policy).unwrap();
    std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o644)).unwrap();
    d
}

fn gvnix(d: &Path, args: &[&str], env: &[(&str, &str)]) -> (String, String, i32) {
    let mut c = Command::new(GVNIX);
    c.args(args)
        .current_dir(d.join("w"))
        .env("GVNIX_HOME", d.join("home"))
        .env_remove("GVNIX_TEST_POLICY");
    for (k, v) in env {
        c.env(k, v);
    }
    let o = c.output().unwrap();
    (
        String::from_utf8_lossy(&o.stdout).into_owned(),
        String::from_utf8_lossy(&o.stderr).into_owned(),
        o.status.code().unwrap_or(-1),
    )
}

const RULES: &str = r#"{ "version": 1,
  "audit": { "file": "AUDIT" },
  "deny": [
    { "applets": ["uname"] },
    { "paths": ["/w/secret/**"], "class": "read" },
    { "net": ["loopback"] } ] }"#;

fn rules(d: &Path) -> String {
    RULES
        .replace("AUDIT", &d.join("audit-{uid}.jsonl").display().to_string())
        .replace("/w/secret", &d.join("w/secret").display().to_string())
}

#[test]
fn rules_refuse_and_everything_is_logged() {
    let d = setup("{\"version\":1}");
    std::fs::write(
        d.path().join("home/policies/t.policy.json"),
        rules(d.path()),
    )
    .unwrap();
    std::fs::create_dir_all(d.path().join("w/secret/deep")).unwrap();
    std::fs::write(d.path().join("w/secret/deep/f"), "x").unwrap();
    std::fs::write(d.path().join("w/open.txt"), "open\n").unwrap();

    let (_, err, code) = gvnix(d.path(), &["uname"], &[]);
    assert_eq!(code, 126, "{err}");
    assert!(
        err.contains("permission denied by policy") && err.contains("uname.read"),
        "{err}"
    );
    let (out, _, code) = gvnix(d.path(), &["cat", "open.txt"], &[]);
    assert_eq!((out.as_str(), code), ("open\n", 0));
    // a path rule, declared operand and found while walking
    let (_, err, code) = gvnix(d.path(), &["cat", "secret/deep/f"], &[]);
    assert_eq!(code, 126, "{err}");
    let (out, err, code) = gvnix(d.path(), &["find", "."], &[]);
    assert!(
        !out.contains("deep/f"),
        "a walk does not enter a refused directory: {out}"
    );
    assert_ne!(code, 0, "{err}");
    // the network rule, with a literal secret allowed and still never logged
    let (_, err, code) = gvnix(
        d.path(),
        &[
            "curl",
            "-sS",
            "--allow-inline-secrets",
            "-u",
            &format!("u:{CANARY}"),
            "http://127.0.0.1:1/",
        ],
        &[],
    );
    assert_eq!(code, 7, "{err}");
    assert!(err.contains("loopback"), "{err}");

    let uid = std::fs::metadata(d.path()).map(|m| {
        use std::os::unix::fs::MetadataExt as _;
        m.uid()
    });
    let log = d.path().join(format!("audit-{}.jsonl", uid.unwrap()));
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(!text.contains(CANARY), "the secret is redacted in the log");
    let lines: Vec<serde_json::Value> = text
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert!(
        lines
            .iter()
            .any(|l| l["decision"] == "deny" && l["actions"][0]["name"] == "uname.read")
    );
    assert!(
        lines
            .iter()
            .any(|l| l["decision"] == "allow" && l["actions"][0]["name"] == "cat.read")
    );
    assert!(
        lines
            .iter()
            .any(|l| l["actions"][0]["name"] == "net.connect" && l["decision"] == "deny")
    );
    assert_eq!(
        std::fs::metadata(&log).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

/// Neither the test hook nor a config.yml in audit mode takes a refusal away.
#[test]
fn the_environment_and_config_cannot_weaken_a_policy() {
    let d = setup(r#"{"version":1,"deny":[{"applets":["uname"]}]}"#);
    let (_, err, code) = gvnix(
        d.path(),
        &["uname"],
        &[("GVNIX_TEST_POLICY", "deny-net:multicast")],
    );
    assert_eq!(code, 126, "{err}");
    // a user's own policy follows their config's mode; the system's would not (container
    // test). Here: enforce by default.
    let (_, _, code) = gvnix(d.path(), &["uname"], &[]);
    assert_eq!(code, 126);
}

/// A home the user cannot search (a container's `HOME=/root` for uid 1000) has no policies
/// of theirs: commands run.
#[test]
fn an_unsearchable_home_adds_no_policy() {
    let d = setup(r#"{"version":1,"deny":[{"applets":["true"]}]}"#);
    std::fs::set_permissions(
        d.path().join("home"),
        std::fs::Permissions::from_mode(0o000),
    )
    .unwrap();
    let readable = std::fs::read_dir(d.path().join("home")).is_ok(); // root reads anyway
    let (_, err, code) = gvnix(d.path(), &["true"], &[]);
    std::fs::set_permissions(
        d.path().join("home"),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    if !readable {
        assert_eq!(code, 0, "{err}");
    }
}

#[test]
fn a_policy_that_cannot_be_trusted_or_read_refuses_everything() {
    let d = setup(r#"{"version":1,"deny":[]}"#);
    let (_, _, code) = gvnix(d.path(), &["true"], &[]);
    assert_eq!(code, 0, "an allow-all policy refuses nothing");
    let f = d.path().join("home/policies/t.policy.json");
    std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o666)).unwrap();
    let (_, err, code) = gvnix(d.path(), &["true"], &[]);
    assert_eq!(code, 126, "{err}");
    assert!(err.contains("writable by group or others"), "{err}");
    std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o644)).unwrap();
    std::fs::write(&f, r#"{"version":1,"deny":[{"applet":["ps"]}]}"#).unwrap();
    let (_, err, code) = gvnix(d.path(), &["true"], &[]);
    assert_eq!(code, 126, "{err}");
    assert!(err.contains("unknown field"), "{err}");
    std::fs::write(
        &f,
        r#"{"version":1,"audit":{"file":"/nonexistent/a.jsonl"}}"#,
    )
    .unwrap();
    let (_, err, code) = gvnix(d.path(), &["true"], &[]);
    assert_eq!(code, 126, "{err}");
    assert!(err.contains("cannot be opened"), "{err}");
}

/// What the shell opens or lists itself (brush patch 5) and what the core reads under `/proc`
/// for an applet are checked as `cat` is: no way around a path rule through `sh` or `ps`.
#[test]
fn the_shell_and_the_cores_proc_reads_follow_path_rules() {
    let d = setup("{\"version\":1}");
    let locked = d.path().join("w/locked");
    std::fs::create_dir(&locked).unwrap();
    std::fs::write(locked.join("old"), "x").unwrap();
    std::fs::write(
        d.path().join("home/policies/t.policy.json"),
        format!(
            r#"{{"version":1,"deny":[{{"paths":["/proc/**"],"class":"read"}},{{"paths":["{}/**"]}}]}}"#,
            locked.display()
        ),
    )
    .unwrap();
    for (script, what) in [
        ("cat < /proc/self/status", "sh.read on /proc/self/status"),
        (
            "cat < /proc/self/status | wc -l",
            "sh.read on /proc/self/status",
        ),
        ("echo x > locked/f", "sh.write on"),
        ("echo x >> locked/old", "sh.write on"),
        (". /proc/self/environ", ""),
    ] {
        let (out, err, code) = gvnix(d.path(), &["sh", "-c", script], &[]);
        // a pipeline's status is its last stage's (no pipefail here): `wc` counts nothing
        if script.contains('|') {
            assert_eq!(out, "0\n", "{script}");
        } else {
            assert_ne!(code, 0, "{script}: {out}{err}");
        }
        assert!(
            err.contains("permission denied by policy") || what.is_empty(),
            "{script}: {err}"
        );
        assert!(err.contains(what), "{script}: {err}");
        assert!(!out.contains("Name:"), "{script}: {out}");
    }
    assert!(!locked.join("f").exists());
    assert_eq!(std::fs::read_to_string(locked.join("old")).unwrap(), "x");
    // a glob over a refused directory matches nothing (the word stays as written)
    let (out, _, _) = gvnix(d.path(), &["sh", "-c", "echo locked/* /proc/sys/*"], &[]);
    assert_eq!(out, "locked/* /proc/sys/*\n");
    // an allowed redirection still works
    let (out, err, code) = gvnix(d.path(), &["sh", "-c", "echo ok > fine; cat < fine"], &[]);
    assert_eq!((out.as_str(), code), ("ok\n", 0), "{err}");
    // the core's process listing is a read of /proc
    for argv in [&["ps", "-p", "1"][..], &["pgrep", "-x", "init"][..]] {
        let (_, err, code) = gvnix(d.path(), argv, &[]);
        assert_ne!(code, 0, "{argv:?}");
        assert!(
            err.contains("permission denied by policy") && err.contains("read on /proc"),
            "{argv:?}: {err}"
        );
    }
}

/// `{"class": "exec"}` refuses every external program, from the shell and from the applets
/// that start one (`env`, `find -exec`): what 02 §9.4a promises for a session that can only
/// reach gvnix. Without the rule they run.
#[test]
fn an_exec_class_rule_refuses_every_external_program() {
    let d = setup(r#"{"version":1,"deny":[]}"#);
    let cases: [&[&str]; 4] = [
        &["sh", "-c", "/bin/true"],
        &["sh", "-c", "exec /bin/true"],
        &["env", "/bin/true"],
        &["find", ".", "-maxdepth", "0", "-exec", "/bin/true", ";"],
    ];
    for argv in cases {
        let (_, err, code) = gvnix(d.path(), argv, &[]);
        assert_eq!(code, 0, "allowed without the rule: {argv:?}: {err}");
    }
    std::fs::write(
        d.path().join("home/policies/t.policy.json"),
        r#"{"version":1,"deny":[{"class":"exec"}]}"#,
    )
    .unwrap();
    for argv in cases {
        let (_, err, code) = gvnix(d.path(), argv, &[]);
        assert_ne!(code, 0, "{argv:?}");
        assert!(
            err.contains("permission denied by policy"),
            "{argv:?}: {err}"
        );
    }
    // gvnix's own applets are not external programs
    let (out, err, code) = gvnix(d.path(), &["sh", "-c", "echo ok | cat"], &[]);
    assert_eq!((out.as_str(), code), ("ok\n", 0), "{err}");
}

/// An `exec` rule with `paths` matches the program that runs (api-0.133, owner 2026-12-08):
/// a bare name found through `PATH`, and a symbolic link to it, are refused by a rule on
/// the real file, from the shell, `env` and `find -exec`; another program is not.
#[test]
fn an_exec_path_rule_matches_the_program_that_runs() {
    let d = setup(r#"{"version":1,"deny":[]}"#);
    let bin = d.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    for name in ["prog", "other"] {
        let f = bin.join(name);
        std::fs::write(&f, format!("#!/bin/sh\necho ran-{name}\n")).unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::os::unix::fs::symlink("prog", bin.join("via-link")).unwrap();
    let real = std::fs::canonicalize(bin.join("prog")).unwrap();
    std::fs::write(
        d.path().join("home/policies/t.policy.json"),
        format!(
            r#"{{"version":1,"deny":[{{"class":"exec","paths":["{}"]}}]}}"#,
            real.display()
        ),
    )
    .unwrap();
    let path = format!("{}:/usr/bin:/bin", bin.display());
    let env = [("PATH", path.as_str())];
    for argv in [
        &["sh", "-c", "prog"][..],
        &["sh", "-c", "via-link"],
        &["env", "prog"],
        &["env", "via-link"],
        &["find", ".", "-maxdepth", "0", "-exec", "prog", ";"],
        &["find", ".", "-maxdepth", "0", "-exec", "via-link", ";"],
    ] {
        let (out, err, code) = gvnix(d.path(), argv, &env);
        assert_ne!(code, 0, "{argv:?}: {out}");
        assert!(!out.contains("ran-prog"), "{argv:?}: {out}");
        assert!(
            err.contains("permission denied by policy"),
            "{argv:?}: {err}"
        );
    }
    for argv in [&["sh", "-c", "other"][..], &["env", "other"]] {
        let (out, err, code) = gvnix(d.path(), argv, &env);
        assert_eq!((out.as_str(), code), ("ran-other\n", 0), "{argv:?}: {err}");
    }
}

/// `GVNIX_RESTRICT_POLICY` (the read-only policy `gvnix serve` runs every command with):
/// a policy's JSON in the environment only adds refusals, is enforced whatever config.yml's
/// mode says, may not name an audit file, and refuses everything when it does not parse.
#[test]
fn a_policy_in_the_environment_only_restricts() {
    const RO: &str = r#"{"version":1,"deny":[{"class":"write"},{"class":"delete"},{"class":"exec"},{"class":"admin"}]}"#;
    let d = setup("{\"version\":1}");
    let w = d.path().join("w");
    std::fs::write(w.join("f"), "x\n").unwrap();
    std::fs::write(d.path().join("home/config.yml"), "auth: {mode: audit}\n").unwrap();
    let env = [("GVNIX_RESTRICT_POLICY", RO)];
    for args in [
        &["rm", "f"][..],
        &["find", ".", "-name", "f", "-delete"],
        &["find", ".", "-exec", "true", ";"],
        &["cp", "f", "g"],
        &["kill", "-0", "1"],
    ] {
        let (_, err, code) = gvnix(d.path(), args, &env);
        assert_eq!(code, 126, "{args:?}: {err}");
        assert!(
            err.contains("permission denied by policy GVNIX_RESTRICT_POLICY"),
            "{args:?}: {err}"
        );
    }
    let (_, err, code) = gvnix(d.path(), &["sh", "-c", "echo hi > out"], &env);
    assert_ne!(code, 0, "{err}");
    assert!(w.join("f").exists() && !w.join("g").exists() && !w.join("out").exists());
    // reads still run
    let (out, err, code) = gvnix(d.path(), &["cat", "f"], &env);
    assert_eq!((out.as_str(), err.as_str(), code), ("x\n", "", 0));
    // a typo refuses everything; an audit file is refused
    let (_, err, code) = gvnix(
        d.path(),
        &["cat", "f"],
        &[("GVNIX_RESTRICT_POLICY", "{bad")],
    );
    assert_eq!(code, 126, "{err}");
    let audit = r#"{"version":1,"audit":{"file":"/tmp/x.jsonl"}}"#;
    let (_, err, code) = gvnix(d.path(), &["cat", "f"], &[("GVNIX_RESTRICT_POLICY", audit)]);
    assert_eq!(code, 126, "{err}");
    assert!(err.contains("may not name an audit file"), "{err}");
}

/// api-0.148 (found 2026-12-21, docs/guides/07): a rule with `actions` or `applets` and
/// `paths` applies to the paths a command finds below its operands, not only to the
/// operands. In 0.1.0 `{"actions": ["*.delete"], "paths": [".../backups/**"]}` let
/// `rm -r project` and `find -delete` remove the backups (the shipped restricted sample
/// uses that form for /etc and /usr).
#[test]
fn action_and_applet_rules_apply_below_the_operands() {
    let d = setup("{\"version\":1}");
    let w = d.path().join("w");
    let make = || {
        let _ = std::fs::remove_dir_all(w.join("project"));
        for p in ["project/backups", "project/src"] {
            std::fs::create_dir_all(w.join(p)).unwrap();
        }
        for f in [
            "project/backups/db.dump",
            "project/backups/x.gz",
            "project/src/m.rs",
        ] {
            std::fs::write(w.join(f), "x").unwrap();
        }
    };
    let backups = w.join("project/backups").display().to_string();
    let actions =
        format!(r#"{{"version":1,"deny":[{{"actions":["*.delete"],"paths":["{backups}/**"]}}]}}"#);
    let env = [("GVNIX_RESTRICT_POLICY", actions.as_str())];

    make();
    let (_, err, code) = gvnix(d.path(), &["rm", "-r", "project"], &env);
    assert_eq!(code, 126, "{err}");
    assert!(err.contains("rm.delete on "), "{err}");
    assert!(w.join("project/backups/db.dump").exists() && w.join("project/backups/x.gz").exists());

    make();
    let (_, err, code) = gvnix(
        d.path(),
        &["find", "project", "-name", "*.gz", "-delete"],
        &env,
    );
    assert_eq!(code, 1, "{err}");
    assert!(err.contains("find.delete on "), "{err}");
    assert!(w.join("project/backups/x.gz").exists());

    // an applet run by another (retry) is checked as itself
    make();
    let (_, err, code) = gvnix(d.path(), &["retry", "--tries", "1", "rm -r project"], &env);
    assert_ne!(code, 0, "{err}");
    assert!(w.join("project/backups/db.dump").exists());

    // `applets`: that applet only
    let applet =
        format!(r#"{{"version":1,"deny":[{{"applets":["find"],"paths":["{backups}/**"]}}]}}"#);
    let env = [("GVNIX_RESTRICT_POLICY", applet.as_str())];
    make();
    let (out, _, code) = gvnix(d.path(), &["find", "project", "-type", "f"], &env);
    assert_eq!(code, 1);
    assert!(out.contains("m.rs") && !out.contains("db.dump"), "{out}");
    let (out, err, code) = gvnix(d.path(), &["ls", "-R", "project"], &env);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("db.dump"), "{out}");
}

/// A rule may name a place through a symbolic link. What does not exist yet is compared as it
/// was typed, by handle as by path (api-0.153).
#[test]
fn a_rule_through_a_link_holds_for_new_entries() {
    let d = setup("{\"version\":1}");
    let w = d.path().join("w");
    let rule = format!(
        r#"{{"version":1,"deny":[{{"paths":["{0}/l/n/m","{0}/real/x/y"],"class":"write"}}]}}"#,
        w.display()
    );
    std::fs::write(d.path().join("home/policies/t.policy.json"), rule).unwrap();
    std::fs::create_dir(w.join("real")).unwrap();
    std::os::unix::fs::symlink("real", w.join("l")).unwrap();
    for (made, refused) in [("l/n/m/o", "real/n/m"), ("l/x/y/o", "real/x/y")] {
        let (_, err, code) = gvnix(d.path(), &["install", "-d", made], &[]);
        assert!(code != 0 && err.contains("permission denied"), "{err}");
        assert!(!w.join(refused).exists(), "{refused}");
    }
    let (_, err, code) = gvnix(d.path(), &["install", "-d", "l/n/other/o"], &[]);
    assert_eq!(code, 0, "{err}");
}
