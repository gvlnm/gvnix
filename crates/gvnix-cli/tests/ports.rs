//! `gvnix ports list | show | check | test | new` (C4.10, 02 §7.1) through the real binary.

use std::path::Path;
use std::process::{Command, Output};

const GVNIX: &str = env!("CARGO_BIN_EXE_gvnix");

fn gvnix(dir: &Path, args: &[&str]) -> Output {
    Command::new(GVNIX)
        .args(args)
        .current_dir(dir)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("LC_ALL", "C.UTF-8")
        .env("HOME", dir)
        .env("GVNIX_HOME", dir.join("home"))
        .output()
        .unwrap()
}

fn text(o: &Output, d: &Path) -> (String, String, i32) {
    let t = d.display().to_string();
    (
        String::from_utf8_lossy(&o.stdout).replace(&t, "<tmp>"),
        String::from_utf8_lossy(&o.stderr).replace(&t, "<tmp>"),
        o.status.code().unwrap_or(-1),
    )
}

fn put(d: &Path, rel: &str, s: &str) {
    let p = d.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, s).unwrap();
}

#[test]
fn new_list_show_check_test() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    // new: a 0600 template under $GVNIX_HOME (or ./.gvnix with --here), never overwritten
    let (out, _, code) = text(&gvnix(d, &["ports", "new", "file/daily"]), d);
    assert_eq!(code, 0);
    assert_eq!(
        out,
        "wrote <tmp>/home/ports/file/daily.yml (mode 0600); use it as --port NAME=@file/daily\n"
    );
    let mode = Command::new("stat")
        .args(["-c", "%a"])
        .arg(d.join("home/ports/file/daily.yml"))
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&mode.stdout).trim(), "600");
    let (_, err, code) = text(&gvnix(d, &["ports", "new", "file/daily"]), d);
    assert_eq!(code, 1);
    assert!(
        err.ends_with("daily.yml: exists; not overwritten\n"),
        "{err}"
    );
    assert_eq!(
        text(&gvnix(d, &["ports", "new", "file/proj", "--here"]), d).2,
        0
    );
    put(d, ".gvnix/ports/file/proj.prod.yml", "path: prod.txt\n");
    put(
        d,
        "home/ports/file/proj.yml",
        "kind: file\nversion: 1\npath: x\n",
    );
    // list: search order, overlays, shadowed
    let (out, _, code) = text(&gvnix(d, &["ports", "list"]), d);
    assert_eq!(code, 0);
    assert_eq!(
        out,
        "file/proj                <tmp>/.gvnix/ports/file/proj.yml  (overlays: prod)\n\
         file/daily               <tmp>/home/ports/file/daily.yml\n\
         file/proj                <tmp>/home/ports/file/proj.yml  (shadowed by an earlier directory)\n"
    );
    // show: the files, the merged settings, what it resolves to
    let (out, _, code) = text(
        &gvnix(d, &["ports", "show", "file/proj", "--profile", "prod"]),
        d,
    );
    assert_eq!(code, 0);
    assert!(
        out.starts_with(
            "# <tmp>/.gvnix/ports/file/proj.yml\n# <tmp>/.gvnix/ports/file/proj.prod.yml\n"
        ),
        "{out}"
    );
    assert!(out.contains("path: prod.txt\n"), "{out}");
    assert!(
        out.ends_with("# resolves to: file:prod.txt?format=jsonl\n"),
        "{out}"
    );
    // test: nothing created
    let (out, _, code) = text(&gvnix(d, &["ports", "test", "file/daily"]), d);
    assert_eq!(code, 0);
    assert_eq!(
        out,
        "ok: file:out.jsonl (will be created in <tmp>; nothing created now)\n"
    );
    assert!(!d.join("out.jsonl").exists());
    put(
        d,
        ".gvnix/ports/file/nodir.yml",
        "kind: file\nversion: 1\npath: nodir/x\n",
    );
    let (_, err, code) = text(&gvnix(d, &["ports", "test", "file/nodir"]), d);
    assert_eq!(code, 1);
    assert!(
        err.contains("directory <tmp>/nodir does not exist"),
        "{err}"
    );
    // check: every profile and overlay; a bad one fails it
    let (out, _, code) = text(&gvnix(d, &["ports", "check"]), d);
    assert_eq!(code, 0, "{out}");
    assert!(out.ends_with("3 profile(s), 0 problem(s)\n"), "{out}");
}

/// A value that looks like a secret is never printed, whatever goes wrong around it.
#[test]
fn a_canary_secret_is_never_printed() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    const CANARY: &str = "CANARY-5e1f-never-print";
    put(
        d,
        ".gvnix/ports/file/bad.yml",
        &format!("kind: file\nversion: 1\npath: x\npassword: {CANARY}\n"),
    );
    put(
        d,
        ".gvnix/ports/file/badopt.yml",
        &format!("kind: file\nversion: 1\npath: x\noptions: {{ token: {CANARY} }}\n"),
    );
    for args in [
        &["ports", "check"][..],
        &["ports", "show", "file/bad"],
        &["ports", "show", "file/badopt"],
        &["ports", "test", "file/bad"],
        &["ports", "list"],
        &["seq", "1", "--out_X=n = 1", "--port", "X=@file/bad"],
        &[
            "seq",
            "1",
            "--out_X=n = 1",
            "--port",
            "X=@file/bad",
            "--explain",
        ],
    ] {
        let o = gvnix(d, args);
        let all = format!(
            "{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
        assert!(!all.contains(CANARY), "{args:?} printed the secret: {all}");
    }
    let (out, _, code) = text(&gvnix(d, &["ports", "check"]), d);
    assert_eq!(code, 1);
    assert!(
        out.contains("unknown key 'password' for a file profile"),
        "{out}"
    );
}

#[test]
fn usage() {
    let t = tempfile::tempdir().unwrap();
    let (_, err, code) = text(&gvnix(t.path(), &["ports"]), t.path());
    assert_eq!(code, 2);
    assert!(err.starts_with("usage: gvnix ports list\n"), "{err}");
    let (_, err, code) = text(&gvnix(t.path(), &["ports", "new", "pg/x"]), t.path());
    assert_eq!(code, 2);
    assert!(err.contains("scheme 'pg' has no profiles yet"), "{err}");
}
