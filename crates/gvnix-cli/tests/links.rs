//! Next to GNU's tools (02 §3.5, owner 2026-12-10): `gv-NAME` links run `NAME`, and
//! `gvnix install-links` writes the prefixed and plain sets without touching anything that
//! is not a link to gvnix.

use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::{Command, Stdio};

const GVNIX: &str = env!("CARGO_BIN_EXE_gvnix");

/// stdout, stderr, status
fn run(dir: &Path, prog: &Path, args: &[&str]) -> (String, String, i32) {
    let o = Command::new(prog)
        .args(args)
        .current_dir(dir)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("LC_ALL", "C.UTF-8")
        .env("HOME", dir)
        .env("GVNIX_HOME", dir.join(".gvnix-home"))
        .stdin(Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&o.stdout).into_owned(),
        String::from_utf8_lossy(&o.stderr).into_owned(),
        o.status.code().unwrap_or(-1),
    )
}

fn gvnix(dir: &Path, args: &[&str]) -> (String, String, i32) {
    run(dir, Path::new(GVNIX), args)
}

fn exe() -> std::path::PathBuf {
    std::fs::canonicalize(GVNIX).unwrap()
}

#[test]
fn prefixed_links_run_their_applet_everywhere_a_name_is_read() {
    let d = tempfile::tempdir().unwrap();
    let w = d.path();
    std::fs::write(w.join("f"), "b\na\n").unwrap();
    let (out, err, code) = gvnix(w, &["install-links", "--prefixed", "bin"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("install-links: "), "{out}");
    for n in ["gv-ls", "gv-sort", "gv-cat", "gv-sh"] {
        assert_eq!(
            std::fs::read_link(w.join("bin").join(n)).unwrap(),
            exe(),
            "{n}"
        );
    }
    assert!(!w.join("bin/gv-[").exists());
    assert!(!w.join("bin/ls").exists());
    let b = |n: &str| w.join("bin").join(n);
    // a link; a `__p__` stage; `gvnix gv-X`; `gvnix run`; the shell, under both names
    assert_eq!(run(w, &b("gv-sort"), &["f"]).0, "a\nb\n");
    assert_eq!(
        run(w, &b("gv-cat"), &["f", "__p__", "gv-sort", "-r"]).0,
        "b\na\n"
    );
    assert_eq!(gvnix(w, &["gv-wc", "-l", "f"]).0, "2 f\n");
    assert_eq!(
        gvnix(w, &["run", "gv-seq 3 | gv-sort -r | gv-head -1"]).0,
        "3\n"
    );
    assert_eq!(
        gvnix(w, &["sh", "-c", "gv-seq 3 | gv-tac | gv-head -1"]).0,
        "3\n"
    );
    assert_eq!(run(w, &b("gv-sh"), &["-c", "gv-seq 2 | cat"]).0, "1\n2\n");
    // a mixed pipeline: the applet stage runs as `gvnix gv-seq …` in its own process
    assert_eq!(gvnix(w, &["sh", "-c", "gv-seq 2 | /bin/cat"]).0, "1\n2\n");
    // messages name the applet, as `gvnix ls` does
    let (_, err, code) = run(w, &b("gv-ls"), &["nosuch"]);
    assert_eq!(
        (err.as_str(), code),
        (gvnix(w, &["ls", "nosuch"]).1.as_str(), 2)
    );
    // `gv-` and a name that is no applet: a shell's "not found"
    symlink(GVNIX, w.join("bin/gv-nope")).unwrap();
    let (_, err, code) = run(w, &b("gv-nope"), &[]);
    assert_eq!(code, 127, "{err}");
    assert!(err.contains("gv-nope: no such applet"), "{err}");
}

#[test]
fn plain_links_never_replace_what_is_not_ours() {
    let d = tempfile::tempdir().unwrap();
    let w = d.path();
    let p = w.join("p");
    std::fs::create_dir(&p).unwrap();
    std::fs::write(w.join("mine"), "x").unwrap();
    symlink("../mine", p.join("ls")).unwrap();
    std::fs::write(p.join("cat"), "a file").unwrap();
    symlink("/opt/gone/gvnix", p.join("sort")).unwrap();
    // dry run: the list, nothing written
    let (out, _, code) = gvnix(w, &["install-links", "--plain", "p", "--dry-run"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains(&format!(
        "skip {} (exists, not gvnix)",
        p.join("ls").display()
    )));
    assert!(
        out.contains(&format!("replace {} ->", p.join("sort").display())),
        "{out}"
    );
    assert!(out.contains("dry run: nothing changed"), "{out}");
    assert!(!p.join("wc").exists());
    // the run: the two that are not ours are skipped and the status says so
    let (out, _, code) = gvnix(w, &["install-links", "--plain", "p"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains(", 2 skipped"), "{out}");
    assert!(out.contains("export PATH="), "{out}");
    assert_eq!(
        std::fs::read_link(p.join("ls")).unwrap(),
        Path::new("../mine")
    );
    assert_eq!(std::fs::read(p.join("cat")).unwrap(), b"a file");
    assert_eq!(std::fs::read_link(p.join("sort")).unwrap(), exe());
    assert_eq!(std::fs::read_link(p.join("wc")).unwrap(), exe());
    assert!(!p.join("sh").exists(), "no sh without --with-sh");
    // again: everything in place, nothing written
    let (out, _, _) = gvnix(w, &["install-links", "--plain", "p"]);
    assert!(out.contains("install-links: 0 written"), "{out}");
    let (_, _, _) = gvnix(w, &["install-links", "--plain", "--with-sh", "p"]);
    assert_eq!(std::fs::read_link(p.join("sh")).unwrap(), exe());
    // remove: ours only
    let (out, _, code) = gvnix(w, &["install-links", "--remove", "p"]);
    assert_eq!(code, 0, "{out}");
    let mut left: Vec<String> = std::fs::read_dir(&p)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    left.sort();
    assert_eq!(left, ["cat", "ls"]);
}

#[test]
fn usage_errors() {
    let d = tempfile::tempdir().unwrap();
    for args in [
        &["install-links"][..],
        &["install-links", "p"],
        &["install-links", "--plain"],
        &["install-links", "--plain", "--prefixed", "p"],
        &["install-links", "--prefixed", "--with-sh", "p"],
        &["install-links", "--plain", "--force", "p"],
    ] {
        let (_, err, code) = gvnix(d.path(), args);
        assert_eq!(code, 2, "{args:?}: {err}");
        assert!(err.contains("usage: gvnix install-links"), "{err}");
    }
    assert!(!d.path().join("p").exists());
}

/// A DIR that is a file, and an empty DIR, are named plainly (release sweep 11), exit 1.
#[test]
fn a_dir_that_is_no_directory_is_named_plainly() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("afile"), "x").unwrap();
    let (_, err, code) = gvnix(d.path(), &["install-links", "--prefixed", "afile"]);
    assert_eq!(code, 1, "{err}");
    assert!(err.ends_with("/afile: Not a directory\n"), "{err}");
    assert_eq!(std::fs::read(d.path().join("afile")).unwrap(), b"x");
    let (_, err, code) = gvnix(d.path(), &["install-links", "--prefixed", ""]);
    assert_eq!(code, 1, "{err}");
    assert_eq!(err, "gvnix: install-links: '': No such file or directory\n");
}

#[test]
fn a_policy_rule_refuses_install_links() {
    use std::os::unix::fs::PermissionsExt as _;
    let d = tempfile::tempdir().unwrap();
    let w = d.path();
    let pol = w.join(".gvnix-home/policies");
    std::fs::create_dir_all(&pol).unwrap();
    for p in [w.join(".gvnix-home"), pol.clone()] {
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let f = pol.join("t.policy.json");
    std::fs::write(
        &f,
        r#"{"version":1,"deny":[{"actions":["gvnix.install_links"]}]}"#,
    )
    .unwrap();
    std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o644)).unwrap();
    let o = Command::new(GVNIX)
        .args(["install-links", "--prefixed", "bin"])
        .current_dir(w)
        .env("GVNIX_HOME", w.join(".gvnix-home"))
        .env_remove("GVNIX_TEST_POLICY")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(126), "{err}");
    assert!(err.contains("permission denied by policy"), "{err}");
    assert!(!w.join("bin").exists());
}
