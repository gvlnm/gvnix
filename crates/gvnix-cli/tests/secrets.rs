//! Secrets (02 §10, C6.5 minimal for release 0.1): providers, the scrub, the refusals, and a
//! canary value that never appears in any output.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::process::Command;

const GVNIX: &str = env!("CARGO_BIN_EXE_gvnix");
const CANARY: &str = "c4n4ry-77-never-printed";

struct T {
    d: tempfile::TempDir,
}

impl T {
    fn new() -> T {
        let d = tempfile::tempdir().unwrap();
        let creds = d.path().join("home/creds");
        std::fs::create_dir_all(&creds).unwrap();
        std::fs::set_permissions(&creds, std::fs::Permissions::from_mode(0o700)).unwrap();
        T { d }
    }
    fn put(&self, name: &str, text: &str, mode: u32) {
        let f = self.d.path().join("home/creds").join(name);
        std::fs::write(&f, text).unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(mode)).unwrap();
    }
    fn run(&self, args: &[&str], env: &[(&str, &str)]) -> (String, i32) {
        let mut c = Command::new(GVNIX);
        c.args(args)
            .current_dir(self.d.path())
            .env("GVNIX_HOME", self.d.path().join("home"));
        for (k, v) in env {
            c.env(k, v);
        }
        let o = c.output().unwrap();
        let all = format!(
            "{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
        assert!(!all.contains(CANARY), "the secret leaked: {all}");
        (all, o.status.code().unwrap_or(-1))
    }
}

#[test]
fn env_secrets_resolve_and_leave_the_environment() {
    let t = T::new();
    let env = [("GVNIX_CRED_API__TOKEN", CANARY)];
    assert_eq!(
        t.run(&["secret", "check", "api"], &env),
        ("api: fields token\n".into(), 0)
    );
    // a child of gvnix never inherits them
    let (out, _) = t.run(&["sh", "-c", "env | grep -c GVNIX_CRED_ || true"], &env);
    assert_eq!(out, "0\n");
}

#[test]
fn a_file_secret_must_be_0600() {
    let t = T::new();
    t.put("pg.yml", &format!("user: app\npassword: {CANARY}\n"), 0o644);
    let (out, code) = t.run(&["secret", "check", "pg"], &[]);
    assert_eq!(code, 1);
    assert!(out.contains("must be mode 0600 and yours"), "{out}");
    t.put("pg.yml", &format!("user: app\npassword: {CANARY}\n"), 0o600);
    assert_eq!(
        t.run(&["secret", "check", "pg"], &[]),
        ("pg: fields password, user\n".into(), 0)
    );
    let (out, code) = t.run(&["secret", "list"], &[]);
    assert_eq!((out.as_str(), code), ("file\tpg\n", 0));
}

#[test]
fn reading_a_secret_is_a_policy_decision() {
    let t = T::new();
    t.put("pg.yml", &format!("password: {CANARY}\n"), 0o600);
    let (out, code) = t.run(&["secret", "check", "pg"], &[("GVNIX_TEST_POLICY", "deny")]);
    assert_eq!(code, 1);
    assert!(
        out.contains("permission denied by policy: secret.read on secret pg"),
        "{out}"
    );
}

#[test]
fn a_password_in_a_port_uri_is_refused_and_never_repeated() {
    let t = T::new();
    let uri = format!("postgres://app:{CANARY}@db/x");
    let (out, code) = t.run(
        &[
            "seq",
            "2",
            "--out_X=line > 1",
            "--port",
            &format!("X={uri}"),
        ],
        &[],
    );
    assert_eq!(code, 2);
    assert!(
        out.contains("'postgres://app:***@db/x' has a password in it"),
        "{out}"
    );
    // allowed for development: the next error (no such scheme yet) still hides it
    let (out, code) = t.run(
        &[
            "seq",
            "2",
            "--out_X=line > 1",
            "--port",
            &format!("X={uri}"),
            "--allow-inline-secrets",
        ],
        &[],
    );
    assert_eq!(code, 2);
    assert!(out.contains("postgres://app:***@db/x"), "{out}");
}

/// api-0.119: `secrets: {allow_inline: true}` in the user's config.yml stands for
/// `--allow-inline-secrets` on every command; the value is still never repeated.
#[test]
fn config_allow_inline_takes_a_password_in_a_uri() {
    let t = T::new();
    std::fs::write(
        t.d.path().join("home/config.yml"),
        "secrets:\n  allow_inline: true\n",
    )
    .unwrap();
    let uri = format!("postgres://app:{CANARY}@db/x");
    let (out, code) = t.run(
        &[
            "seq",
            "2",
            "--out_X=line > 1",
            "--port",
            &format!("X={uri}"),
        ],
        &[],
    );
    assert_eq!(code, 2);
    assert!(!out.contains("has a password in it"), "{out}");
    assert!(out.contains("postgres://app:***@db/x"), "{out}");
}
