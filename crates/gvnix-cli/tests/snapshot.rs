//! `--snapshot NAME`, `--diff NAME` and `gvnix snapshot` (01 M5.7, N4): a command's rows
//! stored, then compared by the schema's key.
#![cfg(target_os = "linux")]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const GVNIX: &str = env!("CARGO_BIN_EXE_gvnix");

struct T {
    _dir: tempfile::TempDir,
    root: PathBuf,
}

impl T {
    fn new() -> T {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::create_dir_all(root.join("d/sub")).unwrap();
        std::fs::write(root.join("d/a"), "hi\n").unwrap();
        std::fs::write(root.join("d/sub/b"), "x\n").unwrap();
        T { _dir: dir, root }
    }

    fn p(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }

    fn run_env(&self, args: &[&str], env: &[(&str, &Path)]) -> (String, String, i32) {
        let mut c = Command::new(GVNIX);
        c.args(args)
            .current_dir(&self.root)
            .env("GVNIX_HOME", self.root.join("home"))
            .env("GVNIX_SYSTEM_DIR", self.root.join("sys"))
            .env("TZ", "UTC")
            .env_remove("GVNIX_PIPEFAIL")
            .stdin(Stdio::null());
        for (k, v) in env {
            c.env(k, v);
        }
        let o = c.output().unwrap();
        (
            String::from_utf8(o.stdout).unwrap(),
            String::from_utf8(o.stderr).unwrap(),
            o.status.code().unwrap_or(-1),
        )
    }

    fn run(&self, args: &[&str]) -> (String, String, i32) {
        self.run_env(args, &[])
    }

    fn ok(&self, args: &[&str]) -> String {
        let (out, err, code) = self.run(args);
        assert_eq!(code, 0, "{args:?}: {err}");
        out
    }
}

fn grow(p: &Path, by: usize) {
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new().append(true).open(p).unwrap();
    f.write_all(&vec![b'z'; by]).unwrap();
}

/// The exit gate's round trip: snapshot, grow a file, the diff's top `delta` names it.
#[test]
fn du_round_trip_names_what_grew() {
    let t = T::new();
    let out = t.ok(&["du", "-s", "d", "--snapshot", "a"]);
    assert!(out.ends_with("\td\n"), "the command's own output: {out}");
    assert!(t.p("home/snapshots/du/a.sqlite").is_file());
    // nothing changed: no rows, and --fail-on-change exits 0
    let (out, err, code) = t.run(&["du", "-s", "d", "--diff", "a", "--fail-on-change"]);
    assert_eq!((out.as_str(), err.as_str(), code), ("", "", 0));
    grow(&t.p("d/sub/b"), 200_000);
    let out = t.ok(&[
        "du",
        "-s",
        "d",
        "--diff",
        "a",
        "--sql",
        "ORDER BY delta DESC LIMIT 1",
        "--select",
        "change,key,field",
    ]);
    assert_eq!(out, "changed\td\tsize\n");
    let (_, _, code) = t.run(&["du", "-s", "d", "--diff", "a", "--fail-on-change"]);
    assert_eq!(code, 1, "a change fails the command");
    // --sql decides what counts: no inode change here
    let (out, _, code) = t.run(&[
        "du",
        "-s",
        "d",
        "--diff",
        "a",
        "--fail-on-change",
        "--sql",
        "WHERE field = 'inodes'",
    ]);
    assert_eq!((out.as_str(), code), ("", 0));
    // per file: the grown file is the largest delta
    t.ok(&["du", "-a", "d", "--snapshot", "all"]);
    grow(&t.p("d/a"), 300_000);
    let out = t.ok(&[
        "du",
        "-a",
        "d",
        "--diff",
        "all",
        "--sql",
        "WHERE field = 'size' ORDER BY delta DESC LIMIT 1",
        "--select",
        "key",
    ]);
    assert_eq!(out, "d/a\n");
}

/// api-0.163 (F38): a query names the row's own fields; without one the rows are as before.
#[test]
fn a_diff_carries_the_fields_a_query_names() {
    let t = T::new();
    t.ok(&["find", "d", "-type", "f", "--snapshot", "a"]);
    std::fs::remove_file(t.p("d/a")).unwrap();
    std::fs::write(t.p("d/new"), "12345").unwrap();
    grow(&t.p("d/sub/b"), 8);
    let base = [
        "find",
        "d",
        "-type",
        "f",
        "--diff",
        "a",
        "--diff-ignore",
        "atime,ctime,mtime",
    ];
    let with = |more: &[&str]| t.ok(&[&base[..], more].concat());
    let six = with(&["--sql", "WHERE change <> 'changed'", "--emit", "jsonl"]);
    assert!(
        !six.contains("\"size\"") && six.lines().count() == 2,
        "{six}"
    );
    // old size for what is gone, new size for the rest
    let sql = "WHERE field IS NULL OR field = 'size' ORDER BY path";
    let want = "removed\td/a\t3\nadded\td/new\t5\nchanged\td/sub/b\t10\n";
    assert_eq!(with(&["--sql", sql, "--select", "change,path,size"]), want);
    let (_, err, code) = t.run(&[&base[..], &["--select", "nope"]].concat());
    assert!(
        code != 0 && err.contains("unknown field 'nope' (fields: change, key,"),
        "{err}"
    );
    // the same between two stored ones, and one snapshot's rows
    t.ok(&["find", "d", "-type", "f", "--snapshot", "b"]);
    let stored = [
        "snapshot",
        "diff",
        "find/a",
        "find/b",
        "--sql",
        sql,
        "--select",
        "change,path,size",
    ];
    assert_eq!(t.ok(&stored), want);
    let rows = [
        "snapshot",
        "rows",
        "find/b",
        "--sql",
        "WHERE size = 5",
        "--select",
        "path",
        "--emit",
        "jsonl",
    ];
    assert_eq!(t.ok(&rows), "{\"path\":\"d/new\"}\n");
}

#[test]
fn find_and_ls_rows_added_removed_changed() {
    let t = T::new();
    t.ok(&["find", "d", "--snapshot", "f"]);
    t.ok(&["ls", "-l", "d", "--snapshot", "l"]);
    std::fs::remove_file(t.p("d/a")).unwrap();
    std::fs::write(t.p("d/c"), "new\n").unwrap();
    grow(&t.p("d/sub/b"), 10);
    let out = t.ok(&[
        "find",
        "d",
        "--diff",
        "f",
        "--sql",
        "WHERE field IS NULL OR field = 'size'",
        "--select",
        "change,key,field,old,new,delta",
        "--emit",
        "jsonl",
    ]);
    assert_eq!(
        out,
        "{\"change\":\"changed\",\"key\":\"d/sub/b\",\"field\":\"size\",\"old\":\"2\",\"new\":\"12\",\"delta\":10}\n\
         {\"change\":\"added\",\"key\":\"d/c\",\"field\":null,\"old\":null,\"new\":null,\"delta\":null}\n\
         {\"change\":\"removed\",\"key\":\"d/a\",\"field\":null,\"old\":null,\"new\":null,\"delta\":null}\n"
    );
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(t.p("d/sub/b"), std::fs::Permissions::from_mode(0o600)).unwrap();
    let out = t.ok(&[
        "ls",
        "-l",
        "d",
        "--diff",
        "l",
        "--diff-ignore",
        "mtime,ctime,atime,blocks",
        "--sql",
        "WHERE field = 'mode_str' OR change <> 'changed'",
    ]);
    // ls -l d lists d's entries: sub's size and mode did not change; a and c come and go
    assert_eq!(out, "added\td/c\t\t\t\t\nremoved\td/a\t\t\t\t\n");
}

#[test]
fn checksums_and_set_uid_files() {
    // api-0.141: checksum rows are keyed by file, so a changed binary is a `changed hash`
    use std::os::unix::fs::PermissionsExt;
    let t = T::new();
    std::fs::write(t.p("d/tool"), "v1\n").unwrap();
    std::fs::set_permissions(t.p("d/tool"), std::fs::Permissions::from_mode(0o755)).unwrap();
    t.ok(&["sha256sum", "d/a", "d/tool", "--snapshot", "sums"]);
    t.ok(&[
        "find",
        "d",
        "-type",
        "f",
        "-perm",
        "/6000",
        "--snapshot",
        "suid",
    ]);
    std::fs::write(t.p("d/tool"), "v2\n").unwrap();
    std::fs::set_permissions(t.p("d/tool"), std::fs::Permissions::from_mode(0o4755)).unwrap();
    let out = t.ok(&[
        "sha256sum",
        "d/a",
        "d/tool",
        "--diff",
        "sums",
        "--select",
        "change,key,field",
    ]);
    assert_eq!(out, "changed\td/tool\thash\n");
    // the file that gained set-uid is new among the -perm /6000 rows; --fail-on-change: 1
    let (out, err, code) = t.run(&[
        "find",
        "d",
        "-type",
        "f",
        "-perm",
        "/6000",
        "--diff",
        "suid",
        "--fail-on-change",
    ]);
    assert_eq!(
        (out.as_str(), err.as_str(), code),
        ("added\td/tool\t\t\t\t\n", "", 1)
    );
    // api-0.142: has_mode() and octal() over rows and over a diff row's octal text
    let out = t.ok(&[
        "find",
        "d",
        "-type",
        "f",
        "--sql",
        "SELECT path, octal(mode) AS m WHERE has_mode(mode, '/6000')",
    ]);
    assert_eq!(out, "d/tool\t4755\n");
    std::fs::set_permissions(t.p("d/a"), std::fs::Permissions::from_mode(0o644)).unwrap();
    t.ok(&["find", "d", "-type", "f", "--snapshot", "all"]);
    std::fs::set_permissions(t.p("d/a"), std::fs::Permissions::from_mode(0o2644)).unwrap();
    let out = t.ok(&[
        "find",
        "d",
        "-type",
        "f",
        "--diff",
        "all",
        "--sql",
        "WHERE field = 'mode' AND has_mode(new, 'g+s') AND NOT has_mode(old, 'g+s')",
        "--select",
        "key,old,new",
    ]);
    assert_eq!(out, "d/a\t644\t2644\n");
}

#[test]
fn ps_over_a_fixture_tree() {
    let t = T::new();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../applets/ps/tests/fixtures/proc");
    let proc = t.p("proc");
    copy_tree(&src, &proc);
    let env = [("GVNIX_TEST_PROC", proc.as_path())];
    let (_, err, code) = t.run_env(&["ps", "-e", "--snapshot", "p"], &env);
    assert_eq!(code, 0, "{err}");
    std::fs::remove_dir_all(proc.join("120")).unwrap();
    let (out, err, code) = t.run_env(
        &[
            "ps",
            "-e",
            "--diff",
            "p",
            "--select",
            "change",
            "--fail-on-change",
        ],
        &env,
    );
    assert_eq!((out.as_str(), err.as_str(), code), ("removed\n", "", 1));
}

#[test]
fn ip_over_a_recording_is_unchanged() {
    let t = T::new();
    let rec = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../applets/ip/tests/fixtures/net.txt");
    let env = [("GVNIX_TEST_NETLINK", rec.as_path())];
    for obj in ["addr", "link", "route", "neigh"] {
        let (_, err, code) = t.run_env(&["ip", obj, "--snapshot", obj], &env);
        assert_eq!(code, 0, "{obj}: {err}");
        let (out, err, code) = t.run_env(&["ip", obj, "--diff", obj, "--fail-on-change"], &env);
        assert_eq!((out.as_str(), err.as_str(), code), ("", "", 0), "{obj}");
    }
}

/// The exit gate's `df` round trip (01 M5.7), over the mount and statfs fixtures: the key
/// is the mount point, and the file system that filled up is the top `delta`.
#[test]
fn df_round_trip_names_the_mount_that_filled() {
    let t = T::new();
    let fx = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../applets/df/tests/fixtures/df");
    std::fs::copy(fx.join("mountinfo"), t.p("mountinfo")).unwrap();
    std::fs::copy(fx.join("statfs"), t.p("statfs")).unwrap();
    let (mi, sf) = (t.p("mountinfo"), t.p("statfs"));
    let env = [
        ("GVNIX_TEST_MOUNTINFO", mi.as_path()),
        ("GVNIX_TEST_STATFS", sf.as_path()),
    ];
    let (_, err, code) = t.run_env(&["df", "--snapshot", "m"], &env);
    assert_eq!(code, 0, "{err}");
    let (out, err, code) = t.run_env(&["df", "--diff", "m", "--fail-on-change"], &env);
    assert_eq!((out.as_str(), err.as_str(), code), ("", "", 0), "unchanged");
    // `/` loses 100000 free blocks (and as many available)
    let text = std::fs::read_to_string(&sf).unwrap();
    let grown = text.replace(
        "/ 4096 1000000 300000 200000 ",
        "/ 4096 1000000 200000 100000 ",
    );
    assert_ne!(text, grown, "the fixture's `/` line moved");
    std::fs::write(&sf, grown).unwrap();
    let (out, err, code) = t.run_env(
        &[
            "df",
            "--diff",
            "m",
            "--sql",
            "WHERE field = 'used' ORDER BY delta DESC LIMIT 1",
            "--select",
            "change,key",
        ],
        &env,
    );
    assert_eq!((out.as_str(), err.as_str(), code), ("changed\t/\n", "", 0));
    let (_, _, code) = t.run_env(&["df", "--diff", "m", "--fail-on-change"], &env);
    assert_eq!(code, 1, "a change fails the command");
}

/// The exit gate's `ss` round trip (01 M5.7), over the netlink recording: the key is the
/// protocol and both ends; a socket gone from the recording is `removed`.
#[test]
fn ss_round_trip_names_the_socket_that_closed() {
    let t = T::new();
    let fx = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../applets/ss/tests/fixtures");
    let rec = t.p("net.txt");
    std::fs::copy(fx.join("net.txt"), &rec).unwrap();
    let env = [("GVNIX_TEST_NETLINK", rec.as_path())];
    let (_, err, code) = t.run_env(&["ss", "-tuan", "--snapshot", "s"], &env);
    assert_eq!(code, 0, "{err}");
    let (out, err, code) = t.run_env(&["ss", "-tuan", "--diff", "s", "--fail-on-change"], &env);
    assert_eq!((out.as_str(), err.as_str(), code), ("", "", 0), "unchanged");
    // the first TCP socket of the recording closes
    let text = std::fs::read_to_string(&rec).unwrap();
    let first = text
        .lines()
        .find(|l| l.starts_with("tcp4 "))
        .unwrap()
        .to_string();
    std::fs::write(&rec, text.replacen(&format!("{first}\n"), "", 1)).unwrap();
    let (out, err, code) = t.run_env(
        &[
            "ss",
            "-tuan",
            "--diff",
            "s",
            "--select",
            "change",
            "--fail-on-change",
        ],
        &env,
    );
    assert_eq!((out.as_str(), err.as_str(), code), ("removed\n", "", 1));
}

/// A LIMIT in the stage's query does not cut the snapshot short.
#[test]
fn snapshot_stores_every_row_whatever_the_query() {
    let t = T::new();
    let out = t.ok(&["du", "-a", "d", "--snapshot", "x", "--sql", "LIMIT 1"]);
    assert_eq!(out.lines().count(), 1);
    let show = t.ok(&["snapshot", "show", "du/x"]);
    assert!(show.contains("\nrows: 4\n"), "{show}");
    assert!(show.contains("\nkey: path\n"), "{show}");
    assert!(
        show.contains("\ncommand: du -a d --snapshot x --sql 'LIMIT 1'\n"),
        "{show}"
    );
}

/// api-0.143 (owner 2026-12-09): `--snapshot NAME` never replaces NAME (the message says what
/// holds it and where); `--snapshot-force NAME` does; on a terminal both say where they wrote.
#[test]
fn an_existing_name_is_kept_unless_forced() {
    let t = T::new();
    std::fs::create_dir_all(t.p("x/pip")).unwrap();
    t.ok(&["du", "-s", "d", "--snapshot", "pip1"]);
    let file = t.p("home/snapshots/du/pip1.sqlite");
    let (out, err, code) = t.run(&["du", "-s", "x/pip", "--snapshot", "pip1"]);
    assert_eq!((out.as_str(), code), ("", 1), "{err}");
    let want = format!(
        "du: --snapshot pip1: the snapshot exists: {}, taken ",
        file.display()
    );
    assert!(err.starts_with(&want), "{err}");
    assert!(
        err.ends_with(
            " by 'du -s d --snapshot pip1'; --snapshot-force pip1 replaces it, or use another name\n"
        ),
        "{err}"
    );
    // unchanged: the old rows are still there
    assert!(
        t.ok(&["snapshot", "show", "du/pip1"])
            .contains("command: du -s d --snapshot pip1\n")
    );
    // not a terminal: nothing on stderr
    let (_, err, code) = t.run(&["du", "-s", "x/pip", "--snapshot-force", "pip1"]);
    assert_eq!((err.as_str(), code), ("", 0));
    assert!(
        t.ok(&["snapshot", "show", "du/pip1"])
            .contains("command: du -s x/pip --snapshot-force pip1\n")
    );
    // a terminal's stderr says where
    let (out, err, code) = t.run_env(
        &["du", "-s", "d", "--snapshot", "s:pip1"],
        &[("GVNIX_TEST_STDERR_TTY", Path::new("1"))],
    );
    assert_eq!(code, 0);
    assert!(out.ends_with("\td\n"), "{out}");
    assert_eq!(
        err,
        format!(
            "du: snapshot s:du/pip1 saved: 1 row in {}\n",
            t.p("sys/snapshots/du/pip1.sqlite").display()
        )
    );
    let (_, err, _) = t.run_env(
        &["du", "-s", "d", "--snapshot-force", "pip1"],
        &[("GVNIX_TEST_STDERR_TTY", Path::new("1"))],
    );
    assert_eq!(
        err,
        format!(
            "du: snapshot u:du/pip1 replaced: 1 row in {}\n",
            file.display()
        )
    );
    // the names are each applet's own
    t.ok(&["find", "d", "--snapshot", "pip1"]);
}

#[test]
fn places_list_show_rm() {
    let t = T::new();
    t.ok(&["du", "-s", "d", "--snapshot", "u:base"]);
    // the system's place (GVNIX_SYSTEM_DIR here; /var/lib/gvnix, root's, by default)
    t.ok(&["du", "-s", "d", "--snapshot", "s:base"]);
    grow(&t.p("d/a"), 100_000);
    t.ok(&["du", "-s", "d", "--snapshot-force", "u:base"]);
    // a bare name is the system's first: it predates the growth
    let (_, _, code) = t.run(&["du", "-s", "d", "--diff", "base", "--fail-on-change"]);
    assert_eq!(code, 1);
    let (_, _, code) = t.run(&["du", "-s", "d", "--diff", "u:base", "--fail-on-change"]);
    assert_eq!(code, 0);
    let list = t.ok(&["snapshot", "list"]);
    let labels: Vec<&str> = list
        .lines()
        .map(|l| l.split('\t').next().unwrap())
        .collect();
    assert_eq!(labels, ["s:du/base", "u:du/base"], "{list}");
    assert!(list.lines().all(|l| l.contains("\t1 rows\t")), "{list}");
    // rm: a bare name is the user's
    t.ok(&["snapshot", "rm", "du/base"]);
    assert!(!t.p("home/snapshots/du/base.sqlite").exists());
    assert!(t.p("sys/snapshots/du/base.sqlite").exists());
    let (_, err, code) = t.run(&["snapshot", "rm", "du/base"]);
    assert_eq!(code, 1, "{err}");
    t.ok(&["snapshot", "rm", "s:du/base"]);
    assert_eq!(t.ok(&["snapshot", "list"]), "");
}

#[test]
fn refusals() {
    let t = T::new();
    t.ok(&["du", "d", "--snapshot", "a"]);
    let cases: &[(&[&str], &str)] = &[
        (
            &["cat", "d/a", "--snapshot", "x"],
            "cat: --snapshot: this command writes text, not rows\n",
        ),
        (
            &["du", "d", "--snapshot", "a", "--diff", "a"],
            "du: --snapshot and --diff cannot be used together\n",
        ),
        (
            &["du", "d", "--fail-on-change"],
            "du: --fail-on-change needs --diff NAME\n",
        ),
        (
            &["du", "d", "--diff-ignore", "size"],
            "du: --diff-ignore needs --diff NAME\n",
        ),
        (
            &["du", "d", "--snapshot", "x", "--fail-on-change"],
            "du: --fail-on-change needs --diff NAME, not --snapshot\n",
        ),
        (
            &["du", "d", "--diff", "a", "--diff-ignore", "path"],
            "du: --diff a: --diff-ignore: 'path' is part of the key (path): rows are matched by it\n",
        ),
        (
            &["du", "d", "--diff", "a", "--diff-ignore", "bogus"],
            "du: --diff a: --diff-ignore: no field 'bogus' in coreutils.du@1\n",
        ),
        (
            &["du", "d", "--snapshot", "../x"],
            "du: invalid snapshot name '../x' (letters, digits, '.', '_' and '-', optionally after s: or u:)\n",
        ),
        (
            &["seq", "3", "--snapshot", "x"],
            "seq: --snapshot: rows of coreutils.seq@1 have no key, so they cannot be compared\n",
        ),
    ];
    for (args, want) in cases {
        let (out, err, code) = t.run(args);
        assert_eq!(
            (out.as_str(), err.as_str(), code),
            ("", *want, 2),
            "{args:?}"
        );
    }
    let (_, err, code) = t.run(&["du", "d", "--diff", "nope"]);
    assert_eq!(code, 2);
    assert!(
        err.starts_with("du: no snapshot 'nope' of du (looked for "),
        "{err}"
    );
    // and nothing ran: no snapshot was written by a refused command
    assert!(!t.p("home/snapshots/cat").exists());
    assert!(!t.p("home/snapshots/seq").exists());
}

#[test]
fn explain_lists_the_snapshot_actions() {
    let t = T::new();
    t.ok(&["du", "d", "--snapshot", "a"]);
    let (out, err, code) = t.run(&["du", "d", "--snapshot", "b", "--explain"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("gvnix.snapshot.write (Write) "), "{out}");
    assert!(
        !t.p("home/snapshots/du/b.sqlite").exists(),
        "--explain runs nothing"
    );
    let (out, _, _) = t.run(&["du", "d", "--diff", "a", "--explain"]);
    assert!(out.contains("gvnix.snapshot.read (Read) "), "{out}");
}

fn copy_tree(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for e in std::fs::read_dir(src).unwrap() {
        let e = e.unwrap();
        let ty = e.file_type().unwrap();
        let to = dst.join(e.file_name());
        if ty.is_symlink() {
            std::os::unix::fs::symlink(std::fs::read_link(e.path()).unwrap(), &to).unwrap();
        } else if ty.is_dir() {
            copy_tree(&e.path(), &to);
        } else {
            std::fs::copy(e.path(), &to).unwrap();
        }
    }
}

#[test]
fn df_rows_by_mount_point() {
    let t = T::new();
    t.ok(&["df", "d", "--snapshot", "m"]);
    // the file system's counters move with anything else on it: compare what stays
    let (out, err, code) = t.run(&[
        "df",
        "d",
        "--diff",
        "m",
        "--diff-ignore",
        "used,avail,use_pct,iused,iavail,iuse_pct",
        "--fail-on-change",
    ]);
    assert_eq!((out.as_str(), err.as_str(), code), ("", "", 0));
    let show = t.ok(&["snapshot", "show", "df/m"]);
    assert!(show.contains("\nkey: target\n"), "{show}");
}

/// Two stored snapshots compared (two weekly `locate` databases are compared the same way).
#[test]
fn snapshot_diff_of_two_files() {
    let t = T::new();
    t.ok(&["find", "d", "--snapshot", "w1"]);
    grow(&t.p("d/a"), 5);
    std::fs::remove_file(t.p("d/sub/b")).unwrap();
    t.ok(&["find", "d", "--snapshot", "w2"]);
    let out = t.ok(&[
        "snapshot",
        "diff",
        "--diff-ignore",
        "mtime,ctime,atime",
        "find/w1",
        "home/snapshots/find/w2.sqlite",
    ]);
    assert_eq!(
        out, "changed\td/a\tsize\t3\t8\t5\nremoved\td/sub/b\t\t\t\t\n",
        "{out}"
    );
    let (_, _, code) = t.run(&["snapshot", "diff", "--fail-on-change", "find/w1", "find/w2"]);
    assert_eq!(code, 1);
    let (out, _, code) = t.run(&["snapshot", "diff", "--fail-on-change", "find/w2", "find/w2"]);
    assert_eq!((out.as_str(), code), ("", 0));
    t.ok(&["du", "d", "--snapshot", "x"]);
    let (_, err, code) = t.run(&["snapshot", "diff", "du/x", "find/w2"]);
    assert_eq!(code, 2);
    assert!(
        err.contains("different rows (coreutils.du@1 and gvnix.find@1)"),
        "{err}"
    );
}
