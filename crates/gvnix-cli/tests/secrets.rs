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
        ("api: fields token (from the environment)\n".into(), 0)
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
        ("pg: fields password, user (from the file)\n".into(), 0)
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

/// `gvnix secret` without a TPM: what is refused, and that nothing is written then.
#[test]
fn setting_needs_a_master_key_and_a_value_off_the_command_line() {
    let t = T::new();
    for (args, code, want) in [
        (
            &["secret", "set", "db", "password"][..],
            1,
            "gvnix secret init",
        ),
        (
            &["secret", "set", "db", "password", CANARY_ARG],
            2,
            "not an argument",
        ),
        (&["secret", "set", "db", "hosts"], 2, "not a secret"),
        (
            &["secret", "set", "../db", "password"],
            2,
            "name is letters",
        ),
        (&["secret", "set", "db", "a:b"], 2, "name is letters"),
        (&["secret", "init", "--profile", "x"], 2, "belongs to"),
        (&["secret", "list", "--pin"], 2, "belong to init"),
    ] {
        let (out, c) = t.run(args, &[]);
        assert_eq!(c, code, "{args:?}: {out}");
        assert!(out.contains(want), "{args:?}: {out}");
    }
    let n = std::fs::read_dir(t.d.path().join("home/creds"))
        .unwrap()
        .count();
    assert_eq!(n, 0);
    // an encrypted value without its key says so, and is not taken for the value
    t.put("db.yml", "user: u\npassword: enc:v1:AAAA\n", 0o600);
    let (out, c) = t.run(&["secret", "check", "db"], &[]);
    assert_eq!(c, 1, "{out}");
    assert!(
        out.contains("field password") && out.contains("no master key"),
        "{out}"
    );
}

const CANARY_ARG: &str = "typed-by-mistake";

/// A TPM in software (`swtpm`), stopped at the end.
#[cfg(target_os = "linux")]
struct Swtpm(std::process::Child, u16);

#[cfg(target_os = "linux")]
impl Swtpm {
    fn start(state: &std::path::Path) -> Swtpm {
        std::fs::create_dir_all(state).unwrap();
        for _ in 0..20 {
            // the tools take the control port to be the next one
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = l.local_addr().unwrap().port();
            drop(l);
            if port == u16::MAX {
                continue;
            }
            let mut c = Command::new("swtpm")
                .args(["socket", "--tpm2", "--flags", "not-need-init,startup-clear"])
                .args(["--tpmstate", &format!("dir={}", state.display())])
                .args(["--server", &format!("type=tcp,port={port}")])
                .args(["--ctrl", &format!("type=tcp,port={}", port + 1)])
                .spawn()
                .unwrap();
            for _ in 0..100 {
                std::thread::sleep(std::time::Duration::from_millis(20));
                if c.try_wait().unwrap().is_some() {
                    break;
                }
                if std::net::TcpStream::connect(("127.0.0.1", port + 1)).is_ok() {
                    return Swtpm(c, port);
                }
            }
            let _ = c.kill();
            let _ = c.wait();
        }
        panic!("swtpm does not start");
    }
    fn tcti(&self) -> String {
        format!("swtpm:host=127.0.0.1,port={}", self.1)
    }
}

#[cfg(target_os = "linux")]
impl Drop for Swtpm {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// With the real tools and a software TPM. `GVNIX_TEST_TPM=1` makes a missing one a failure.
#[cfg(target_os = "linux")]
#[test]
fn values_are_sealed_by_the_tpm() {
    use std::io::Write as _;
    let there = |p: &str| std::path::Path::new(p).exists();
    if !(there("/usr/bin/tpm2_create") && there("/usr/bin/swtpm")) {
        assert!(
            std::env::var_os("GVNIX_TEST_TPM").is_none(),
            "no tpm2-tools or swtpm"
        );
        eprintln!("SKIPPED: tpm2-tools and swtpm are not installed");
        return;
    }
    let t = T::new();
    let creds = t.d.path().join("home/creds");
    // not $TMPDIR: Ubuntu's AppArmor profile lets swtpm write in /tmp and the home only
    let soft = tempfile::tempdir_in("/tmp").unwrap();
    let tpm = Swtpm::start(&soft.path().join("tpm1"));
    let tcti = tpm.tcti();
    let run = t.d.path().join("run");
    std::fs::create_dir(&run).unwrap();
    let run_dir = run.to_str().unwrap();
    let env = [
        ("TPM2TOOLS_TCTI", tcti.as_str()),
        ("XDG_RUNTIME_DIR", run_dir),
    ];
    let set = |args: &[&str], value: &str| {
        let mut c = Command::new(GVNIX)
            .args(["secret", "set"])
            .args(args)
            .env("GVNIX_HOME", t.d.path().join("home"))
            .envs(env)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        c.stdin.take().unwrap().write_all(value.as_bytes()).unwrap();
        let o = c.wait_with_output().unwrap();
        let all = String::from_utf8([o.stdout, o.stderr].concat()).unwrap();
        assert!(!all.contains(CANARY), "{all}");
        assert!(o.status.success(), "{args:?}: {all}");
    };
    let (out, c) = t.run(&["secret", "init"], &env);
    assert_eq!(c, 0, "{out}");
    let master = std::fs::read(creds.join(".master")).unwrap();
    let mode = std::fs::metadata(creds.join(".master"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    // a second one only when told
    let (out, c) = t.run(&["secret", "init"], &env);
    assert!(c == 1 && out.contains("--force"), "{out}");
    assert_eq!(std::fs::read(creds.join(".master")).unwrap(), master);

    t.put(
        "api.yml",
        "# the API\nuser: joe # me\ntoken: old\nhosts: [127.0.0.1]\n",
        0o600,
    );
    set(&["api", "token"], &format!("{CANARY}\n"));
    let text = std::fs::read_to_string(creds.join("api.yml")).unwrap();
    assert!(
        text.starts_with("# the API\nuser: joe # me\ntoken: enc:v1:"),
        "{text}"
    );
    assert!(
        text.ends_with("\nhosts: [127.0.0.1]\n") && !text.contains(CANARY),
        "{text}"
    );
    set(&["api", "token", "--profile", "prod"], "prod-token");
    assert_eq!(
        t.run(&["secret", "check", "api"], &env),
        (
            "api: fields token (encrypted), user (from the file)\n".into(),
            0
        )
    );
    let (out, _) = t.run(&["secret", "list"], &env);
    assert_eq!(out, "file\tapi\tencrypted\nfile\tprod/api\tencrypted\n");

    // the value itself arrives where a command sends it
    let sent = |profile: &[&str], env: &[(&str, &str)]| {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", l.local_addr().unwrap());
        let mut c = Command::new(GVNIX)
            .args(["curl", "-s", "-H", "X-Token: {@cred:api.token}", &url])
            .args(profile)
            .env("GVNIX_HOME", t.d.path().join("home"))
            .envs(env.iter().copied())
            .spawn()
            .unwrap();
        let (mut s, _) = l.accept().unwrap();
        let mut b = [0; 4096];
        let n = std::io::Read::read(&mut s, &mut b).unwrap();
        s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n")
            .unwrap();
        c.wait().unwrap();
        String::from_utf8_lossy(&b[..n]).into_owned()
    };
    assert!(sent(&[], &env).contains(&format!("X-Token: {CANARY}\r\n")));
    assert!(sent(&["--profile", "prod"], &env).contains("X-Token: prod-token\r\n"));

    // a value moved to another secret is not read there
    std::fs::copy(creds.join("api.yml"), creds.join("other.yml")).unwrap();
    let (out, c) = t.run(&["secret", "check", "other"], &env);
    assert!(c == 1 && out.contains("cannot be decrypted"), "{out}");
    // nor any on another computer
    let second = Swtpm::start(&soft.path().join("tpm2"));
    let tcti2 = second.tcti();
    let env2 = [
        ("TPM2TOOLS_TCTI", tcti2.as_str()),
        ("XDG_RUNTIME_DIR", run_dir),
    ];
    let (out, c) = t.run(&["secret", "check", "api"], &env2);
    assert!(c == 1 && out.contains("another TPM"), "{out}");
    // a new master key cannot read the old values, and says what to do
    let (out, c) = t.run(&["secret", "init", "--force"], &env);
    assert_eq!(c, 0, "{out}");
    let (out, c) = t.run(&["secret", "check", "api"], &env);
    assert!(c == 1 && out.contains("another master key"), "{out}");
    set(&["api", "token"], "new");
    assert_eq!(t.run(&["secret", "check", "api"], &env).1, 0);
    // Wrong PINs of another program lock the TPM; a key without a PIN still works then.
    let tool = |args: &[&str]| {
        let run = |a: &[&str]| {
            Command::new(format!("/usr/bin/tpm2_{}", a[0]))
                .args(&a[1..])
                .current_dir(t.d.path())
                .env("TPM2TOOLS_TCTI", &tcti)
                .output()
                .unwrap()
        };
        let o = run(args);
        run(&["flushcontext", "-t"]);
        String::from_utf8_lossy(&o.stderr).into_owned()
    };
    std::fs::write(t.d.path().join("data"), "x").unwrap();
    tool(&["createprimary", "-Q", "-C", "o", "-c", "p.ctx"]);
    tool(&[
        "create", "-Q", "-C", "p.ctx", "-i", "data", "-p", "right", "-u", "u", "-r", "r",
    ]);
    tool(&[
        "load", "-Q", "-C", "p.ctx", "-u", "u", "-r", "r", "-c", "o.ctx",
    ]);
    let locked = (0..50).any(|_| tool(&["unseal", "-c", "o.ctx", "-p", "wrong"]).contains("0x921"));
    assert!(locked, "the software TPM does not lock");
    let (out, c) = t.run(&["secret", "check", "api"], &env);
    assert_eq!(c, 0, "{out}");
    // nothing of ours is left behind
    assert_eq!(std::fs::read_dir(&run).unwrap().count(), 0);
}

/// A name in `vault.yml` is read from the server, after the environment and the files; a policy
/// against the network refuses it, and other names never reach the server.
#[test]
fn a_secret_from_vault() {
    use std::io::{BufRead, BufReader, Write as _};
    use std::os::unix::fs::PermissionsExt as _;
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = l.local_addr().unwrap();
    let asked = std::sync::Arc::new(AtomicUsize::new(0));
    let n = asked.clone();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut s = s.unwrap();
            n.fetch_add(1, SeqCst);
            let mut head = BufReader::new(s.try_clone().unwrap()).lines();
            let first = head.next().unwrap().unwrap();
            let token = head
                .map_while(|l| l.ok().filter(|l| !l.is_empty()))
                .any(|l| l == "x-vault-token: tok-local");
            let (status, body) = match token && first.starts_with("GET /v1/secret/data/apps/db ") {
                true => (200, r#"{"data":{"data":{"password":"from-vault"}}}"#),
                false => (403, r#"{"errors":["permission denied"]}"#),
            };
            let len = body.len();
            let _ = write!(
                s,
                "HTTP/1.1 {status} X\r\ncontent-length: {len}\r\n\r\n{body}"
            );
        }
    });
    let t = T::new();
    t.put("boot.yml", "token: tok-local\n", 0o600);
    let yml = t.d.path().join("home/vault.yml");
    let text = format!(
        "version: 1\naddress: http://{at}\nlogin: {{kind: token, credential: boot}}\n\
         secrets: {{db: {{path: secret/apps/db}}}}\n"
    );
    std::fs::write(&yml, text).unwrap();
    std::fs::set_permissions(&yml, std::fs::Permissions::from_mode(0o600)).unwrap();

    let (out, rc) = t.run(&["secret", "check", "db"], &[]);
    assert_eq!((out.trim(), rc), ("db: fields password (from Vault)", 0));
    let (out, _) = t.run(&["secret", "list"], &[]);
    assert!(
        out.contains("file\tboot") && out.contains("vault\tdb"),
        "{out}"
    );
    assert_eq!(asked.load(SeqCst), 1);
    // none of these asks the server
    let (out, rc) = t.run(&["secret", "check", "db"], &[("GVNIX_CRED_DB__TOKEN", "x")]);
    assert_eq!(
        (out.trim(), rc),
        ("db: fields token (from the environment)", 0)
    );
    let (out, _) = t.run(&["secret", "list"], &[("GVNIX_CRED_DB__TOKEN", "x")]);
    assert_eq!(out, "env\tdb\nfile\tboot\nvault\tdb\tnot used\n");
    t.put(
        "mixed.yml",
        "user: app\npassword: \"@cred:db.password\"\n",
        0o600,
    );
    let (out, rc) = t.run(&["secret", "check", "mixed"], &[]);
    assert_eq!(
        (out.trim(), rc),
        (
            "mixed: fields password (from Vault, as db), user (from the file)",
            0
        )
    );
    assert_eq!(asked.load(SeqCst), 2);
    std::fs::remove_file(t.d.path().join("home/creds/mixed.yml")).unwrap();
    let (out, rc) = t.run(&["secret", "check", "typo"], &[]);
    assert!(rc == 1 && out.contains("typo: not found"), "{out}");
    let policy = [("GVNIX_TEST_POLICY", "deny-net:loopback")];
    let (out, rc) = t.run(&["secret", "check", "db"], &policy);
    assert!(rc == 1 && out.contains("refused by policy"), "{out}");
    assert_eq!(asked.load(SeqCst), 2);
}

/// `ops-bot` is `OPS_BOT` in the environment; `list` and `check` say which place is used.
#[test]
fn the_place_a_secret_comes_from() {
    let t = T::new();
    t.put("ops-bot.yml", "token: from-file\n", 0o600);
    t.put("ops-bot.prod.yml", "token: from-file\n", 0o600);
    let (out, rc) = t.run(&["secret", "check", "ops-bot"], &[]);
    assert_eq!(
        (out.trim(), rc),
        ("ops-bot: fields token (from the file)", 0)
    );
    assert_eq!(
        t.run(&["secret", "list"], &[]).0,
        "file\tops-bot\nfile\tprod/ops-bot\n"
    );
    let env = [("GVNIX_CRED_OPS_BOT__TOKEN", "x")];
    let (out, rc) = t.run(&["secret", "check", "ops-bot"], &env);
    assert_eq!(
        (out.trim(), rc),
        ("ops-bot: fields token (from the environment)", 0)
    );
    assert_eq!(
        t.run(&["secret", "list"], &env).0,
        "env\tops_bot\nfile\tops-bot\tnot used\nfile\tprod/ops-bot\n"
    );
    let prod = ["secret", "check", "ops-bot", "--profile", "prod"];
    let (out, _) = t.run(&prod, &env);
    assert!(out.contains("(from the file)"), "{out}");
    let env = [("GVNIX_CRED_PROD__OPS_BOT__TOKEN", "x")];
    let (out, _) = t.run(&prod, &env);
    assert!(out.contains("(from the environment)"), "{out}");
}

/// A field of a file that is another secret's: from a file, the environment or the server.
#[test]
fn a_field_from_another_secret() {
    let t = T::new();
    t.put(
        "db.yml",
        "user: app\npassword: \"@cred:store.pw\"\nhosts: [127.0.0.1]\n",
        0o600,
    );
    t.put("store.yml", &format!("pw: {CANARY}\n"), 0o600);
    let check = |n: &str, env: &[(&str, &str)]| t.run(&["secret", "check", n], env);
    assert_eq!(
        check("db", &[]),
        (
            "db: fields password (from the file, as store), user (from the file)\n".into(),
            0
        )
    );
    let env = [("GVNIX_CRED_STORE__PW", CANARY)];
    assert!(
        check("db", &env)
            .0
            .contains("password (from the environment, as store)")
    );

    // the value arrives, and only where both secrets may go
    let sent = |url_host: &str| {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{url_host}:{}/", l.local_addr().unwrap().port());
        let mut c = Command::new(GVNIX)
            .args([
                "curl",
                "-sS",
                "-m",
                "5",
                "-H",
                "X-P: {@cred:db.password}",
                &url,
            ])
            .env("GVNIX_HOME", t.d.path().join("home"))
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        l.set_nonblocking(true).unwrap();
        let mut got = String::new();
        loop {
            if let Ok((mut s, _)) = l.accept() {
                use std::io::{Read as _, Write as _};
                s.set_nonblocking(false).unwrap();
                let mut b = [0; 4096];
                let n = s.read(&mut b).unwrap();
                got = String::from_utf8_lossy(&b[..n]).into_owned();
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\n\r\n");
            }
            if c.try_wait().unwrap().is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let o = c.wait_with_output().unwrap();
        (got, String::from_utf8_lossy(&o.stderr).into_owned())
    };
    assert!(sent("127.0.0.1").0.contains(&format!("X-P: {CANARY}\r\n")));
    t.put(
        "store.yml",
        &format!("pw: {CANARY}\nhosts: [db.example.net]\n"),
        0o600,
    );
    let (got, err) = sent("127.0.0.1");
    assert!(
        got.is_empty() && err.contains("bound to 127.0.0.1; and to db.example.net"),
        "{got}{err}"
    );

    // what is refused, and never with the value
    let bad = |file: &str, text: &str, why: &str| {
        t.put(file, text, 0o600);
        let (out, rc) = check("db", &[]);
        assert!(rc == 1 && out.contains(why), "{text}: {out}");
    };
    bad(
        "store.yml",
        "other: x\n",
        "secret store: it has no field pw",
    );
    bad(
        "store.yml",
        "pw: \"@cred:db.password\"\n",
        "only one step is allowed",
    );
    bad(
        "db.yml",
        "password: \"@cred:gone.pw\"\n",
        "field password: secret gone: not found",
    );
    for v in [format!("@cred:{CANARY}"), format!("@cred:{CANARY}/x.y")] {
        bad(
            "db.yml",
            &format!("password: \"{v}\"\n"),
            "is not @cred:NAME.FIELD",
        );
    }
    bad(
        "db.yml",
        "p: x\nhosts: \"@cred:store.pw\"\n",
        "field hosts: begins with @cred:",
    );

    // the profile's file over the plain one, in both directions
    t.put("db.yml", "a: \"@cred:store.pw\"\nb: plain\n", 0o600);
    t.put("db.prod.yml", "a: plain\nb: \"@cred:store.pw\"\n", 0o600);
    t.put("store.yml", "pw: x\n", 0o600);
    let (out, rc) = t.run(&["secret", "check", "db", "--profile", "prod"], &[]);
    assert_eq!(
        (out.as_str(), rc),
        (
            "prod/db: fields a, b (from the file, as prod/store) (from the file)\n",
            0
        )
    );
}
