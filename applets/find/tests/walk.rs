//! In-process tests of the walk, the tests, the actions and the formats (G3), on a tree
//! with pinned times. The expected texts are GNU findutils 4.9.0's for the same tree
//! (checked with the differential harness in the reference container). Paths are
//! absolute (the tests run in parallel), and shown relative to the tree's root.

use applet_find::Find;
use gvnix_applet_api::testing::run_env;
use std::path::{Path, PathBuf};

/// The harness clock: 2026-01-01T00:00:00Z.
const NOW: i64 = 1_767_225_600;

fn pin(p: &Path, secs: i64) {
    use gvnix_test::nix::sys::stat::{UtimensatFlags, utimensat};
    use gvnix_test::nix::sys::time::TimeSpec;
    let t = TimeSpec::new(secs, 0);
    utimensat(
        gvnix_test::nix::fcntl::AT_FDCWD,
        p,
        &t,
        &t,
        UtimensatFlags::NoFollowSymlink,
    )
    .expect("utimensat");
}

struct Tree(PathBuf);

impl Drop for Tree {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        for p in ["d/locked", "d/noexec"] {
            let _ =
                std::fs::set_permissions(self.0.join(p), std::fs::Permissions::from_mode(0o755));
        }
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Tree {
    fn p(&self, rel: &str) -> String {
        self.0.join(rel).to_string_lossy().into_owned()
    }

    /// Runs `find` with `args`, where `@x` is the tree path `x`; the root prefix is cut
    /// from the output.
    fn run(&self, args: &[&str]) -> (String, String, u8) {
        let owned: Vec<String> = args
            .iter()
            .map(|a| match a.strip_prefix('@') {
                Some(r) => self.p(r),
                None => a.to_string(),
            })
            .collect();
        let refs: Vec<&str> = owned.iter().map(String::as_str).collect();
        let o = run_env::<Find>(&refs, b"", &[("TZ", "UTC"), ("LC_ALL", "C.UTF-8")]);
        let root = format!("{}/", self.0.display());
        let cut = |b: &[u8]| String::from_utf8_lossy(b).replace(&root, "");
        (cut(&o.stdout), cut(&o.stderr), o.code)
    }

    fn out(&self, args: &[&str]) -> String {
        let (o, e, c) = self.run(args);
        assert_eq!((e.as_str(), c), ("", 0), "find {args:?}: {o}");
        o
    }

    fn lines(&self, args: &[&str]) -> Vec<String> {
        let mut v: Vec<String> = self.out(args).lines().map(str::to_string).collect();
        v.sort();
        v
    }
}

/// d/
///   a.txt "hello\n" (NOW-10)   b.TXT "b" mode 4755 (NOW-90000)
///   sub/ big.bin 3000 bytes (NOW-200000)  k1 1024 bytes (NOW-3600)  zero "" 0600 (NOW-40d)
///        deep/er/leaf.txt (NOW-400d)
///   empty/   x/ (2711) inx   link -> a.txt   dangling -> nope   hard (= a.txt)
///   up -> ..  (a loop with -L)
fn tree(tag: &str) -> Tree {
    use std::os::unix::fs::{PermissionsExt, symlink};
    // on the target directory's file system: block counts (`%k`, `%S`) are ext4's there
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("find-walk-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let d = root.join("d");
    for s in ["sub/deep/er", "empty", "x"] {
        std::fs::create_dir_all(d.join(s)).unwrap();
    }
    let w = |p: &str, c: &[u8]| std::fs::write(d.join(p), c).unwrap();
    w("a.txt", b"hello\n");
    w("b.TXT", b"b");
    w("sub/big.bin", &[0u8; 3000]);
    w("sub/k1", &[0u8; 1024]);
    w("sub/zero", b"");
    w("sub/deep/er/leaf.txt", b"x");
    w("x/inx", b"x");
    symlink("a.txt", d.join("link")).unwrap();
    symlink("nope", d.join("dangling")).unwrap();
    symlink("..", d.join("sub/up")).unwrap();
    std::fs::hard_link(d.join("a.txt"), d.join("hard")).unwrap();
    let mode = |p: &str, m: u32| {
        std::fs::set_permissions(d.join(p), std::fs::Permissions::from_mode(m)).unwrap()
    };
    mode("a.txt", 0o644);
    mode("b.TXT", 0o4755);
    mode("sub/zero", 0o600);
    mode("x", 0o2711);
    pin(&d.join("a.txt"), NOW - 10);
    pin(&d.join("b.TXT"), NOW - 90_000);
    pin(&d.join("sub/big.bin"), NOW - 200_000);
    pin(&d.join("sub/k1"), NOW - 3_600);
    pin(&d.join("sub/zero"), NOW - 86_400 * 40);
    pin(&d.join("sub/deep/er/leaf.txt"), NOW - 86_400 * 400);
    for p in ["x/inx", "link", "dangling", "sub/up"] {
        pin(&d.join(p), NOW - 500);
    }
    for p in ["sub/deep/er", "sub/deep", "sub", "empty", "x", ""] {
        pin(&d.join(p), NOW - 500);
    }
    Tree(root)
}

#[test]
fn walk_and_names() {
    let t = tree("names");
    let all = t.lines(&["@d"]);
    assert_eq!(all.len(), 17, "{all:?}");
    assert!(all.contains(&"d/sub/deep/er/leaf.txt".to_string()));
    assert_eq!(
        t.lines(&["@d", "-name", "*.txt"]),
        ["d/a.txt", "d/sub/deep/er/leaf.txt"]
    );
    assert_eq!(t.lines(&["@d", "-iname", "*.TXT"]).len(), 3);
    assert_eq!(
        t.lines(&["@d", "-path", "*/er/*"]),
        ["d/sub/deep/er/leaf.txt"]
    );
    assert_eq!(t.lines(&["@d", "-ipath", "*/ER"]), ["d/sub/deep/er"]);
    assert_eq!(
        t.lines(&["@d", "-regex", ".*/\\(k1\\|zero\\)"]),
        ["d/sub/k1", "d/sub/zero"]
    );
    assert_eq!(t.lines(&["@d", "-iregex", ".*B\\.txt"]), ["d/b.TXT"]);
    assert_eq!(t.lines(&["@d", "-lname", "a*"]), ["d/link"]);
    assert_eq!(t.lines(&["@d", "-ilname", "NO*"]), ["d/dangling"]);
    let z = t.out(&["@d/a.txt", "@d/b.TXT", "-print0"]);
    assert_eq!(z, "d/a.txt\0d/b.TXT\0");
    // a trailing slash on a start point is kept, and no second one is added
    assert_eq!(t.lines(&["@d/x/", "-name", "inx"]), ["d/x/inx"]);
    assert_eq!(t.out(&["@d/x/", "-maxdepth", "0", "-name", "x"]), "d/x/\n");
}

#[test]
fn kinds_sizes_and_times() {
    let t = tree("kinds");
    assert_eq!(
        t.lines(&["@d", "-type", "l"]),
        ["d/dangling", "d/link", "d/sub/up"]
    );
    assert_eq!(
        t.lines(&["@d", "-type", "d", "-name", "e*"]),
        ["d/empty", "d/sub/deep/er"]
    );
    assert_eq!(t.lines(&["@d", "-xtype", "l"]), ["d/dangling"]);
    assert_eq!(
        t.lines(&["-L", "@d", "-maxdepth", "1", "-type", "l"]),
        ["d/dangling"]
    );
    assert_eq!(
        t.lines(&["-L", "@d", "-maxdepth", "1", "-xtype", "l"]),
        ["d/dangling", "d/link"]
    );
    assert_eq!(
        t.lines(&["@d", "-size", "+1k", "-type", "f"]),
        ["d/sub/big.bin"]
    );
    assert_eq!(t.lines(&["@d", "-size", "1k", "-type", "f"]).len(), 6);
    assert_eq!(t.lines(&["@d", "-size", "3000c"]), ["d/sub/big.bin"]);
    assert_eq!(
        t.lines(&["@d", "-size", "-1", "-type", "f"]),
        ["d/sub/zero"]
    );
    assert_eq!(t.lines(&["@d", "-empty"]), ["d/empty", "d/sub/zero"]);
    assert_eq!(
        t.lines(&["@d", "-type", "f", "-mtime", "0"]),
        ["d/a.txt", "d/hard", "d/sub/k1", "d/x/inx"]
    );
    assert_eq!(
        t.lines(&["@d", "-type", "f", "-mtime", "+1"]),
        ["d/sub/big.bin", "d/sub/deep/er/leaf.txt", "d/sub/zero"]
    );
    assert_eq!(t.lines(&["@d", "-type", "f", "-mtime", "-1"]).len(), 4);
    assert_eq!(
        t.lines(&["@d", "-type", "f", "-mmin", "-1"]),
        ["d/a.txt", "d/hard"]
    );
    assert_eq!(t.lines(&["@d", "-type", "f", "-mmin", "+60"]).len(), 4);
    assert_eq!(t.lines(&["@d", "-type", "f", "-mmin", "61"]), ["d/sub/k1"]);
    assert_eq!(
        t.lines(&["@d", "-type", "f", "-daystart", "-mtime", "2"]),
        ["d/b.TXT"]
    );
    assert_eq!(
        t.lines(&["@d", "-newer", "@d/sub/k1", "-type", "f"]),
        ["d/a.txt", "d/hard", "d/x/inx"]
    );
    assert_eq!(
        t.lines(&["@d", "-anewer", "@d/sub/k1", "-name", "a.txt"]),
        ["d/a.txt"]
    );
    assert_eq!(
        t.lines(&["@d", "-cnewer", "@d/sub/k1", "-name", "a.txt"]),
        ["d/a.txt"]
    );
    assert_eq!(
        t.lines(&["@d", "-newermt", "2025-12-30", "-type", "f", "-name", "b*"]),
        ["d/b.TXT"]
    );
    assert_eq!(
        t.lines(&["@d", "-newermm", "@d/b.TXT", "-name", "*.txt"]),
        ["d/a.txt"]
    );
    assert!(t.lines(&["@d", "-used", "+10000"]).is_empty());
    assert_eq!(t.lines(&["@d", "-type", "f", "-used", "-1"]).len(), 0);
}

#[test]
fn owners_modes_and_links() {
    let t = tree("modes");
    assert_eq!(t.lines(&["@d", "-perm", "-4000"]), ["d/b.TXT"]);
    assert_eq!(t.lines(&["@d", "-perm", "/2000"]), ["d/x"]);
    assert_eq!(t.lines(&["@d", "-perm", "600"]), ["d/sub/zero"]);
    assert_eq!(t.lines(&["@d", "-perm", "u=rwx,g=x,o=x,g+s"]), ["d/x"]);
    assert_eq!(
        t.lines(&["@d", "-links", "2", "-type", "f"]),
        ["d/a.txt", "d/hard"]
    );
    assert_eq!(
        t.lines(&["@d", "-samefile", "@d/a.txt"]),
        ["d/a.txt", "d/hard"]
    );
    let ino = t.out(&["@d/a.txt", "-printf", "%i"]);
    assert_eq!(t.lines(&["@d", "-inum", &ino]), ["d/a.txt", "d/hard"]);
    let uid = t.out(&["@d/a.txt", "-printf", "%U"]);
    let gid = t.out(&["@d/a.txt", "-printf", "%G"]);
    assert_eq!(
        t.lines(&["@d/a.txt", "-uid", &uid, "-gid", &gid]),
        ["d/a.txt"]
    );
    assert_eq!(
        t.lines(&["@d/a.txt", "-user", &uid, "-group", &gid]),
        ["d/a.txt"]
    );
    assert!(t.lines(&["@d/a.txt", "-uid", "+4000000000"]).is_empty());
    assert!(t.lines(&["@d", "-nouser"]).is_empty() || uid != "0");
    let _ = t.lines(&["@d", "-nogroup"]);
    assert_eq!(
        t.lines(&["@d/a.txt", "-readable", "-writable", "!", "-executable"]),
        ["d/a.txt"]
    );
}

#[test]
fn operators_depth_prune_quit() {
    let t = tree("ops");
    assert_eq!(
        t.lines(&[
            "@d", "(", "-name", "a.txt", "-o", "-name", "sub", ")", "!", "-type", "d"
        ]),
        ["d/a.txt"]
    );
    assert_eq!(
        t.lines(&[
            "@d", "-name", "sub", "-prune", "-o", "-name", "*.bin", "-print"
        ]),
        Vec::<String>::new()
    );
    assert_eq!(
        t.lines(&[
            "@d", "-path", "*/x", "-prune", "-o", "-name", "in*", "-print"
        ]),
        Vec::<String>::new()
    );
    assert_eq!(t.lines(&["@d", "-maxdepth", "1", "-name", "x"]), ["d/x"]);
    assert_eq!(
        t.lines(&["@d", "-mindepth", "3", "-type", "f"]),
        ["d/sub/deep/er/leaf.txt"]
    );
    let depth = t.out(&["@d/sub/deep", "-depth"]);
    assert_eq!(depth, "d/sub/deep/er/leaf.txt\nd/sub/deep/er\nd/sub/deep\n");
    assert_eq!(
        t.out(&["@d", "-name", "a.txt", "-print", "-quit"]),
        "d/a.txt\n"
    );
    assert_eq!(t.out(&["@d", "-quit"]), "");
    assert_eq!(
        t.lines(&["@d/x", "-name", "x", ",", "-name", "inx"]),
        ["d/x/inx"]
    );
    assert_eq!(
        t.lines(&["@d/x", "-false", "-o", "-true", "-a", "-not", "-name", "x"]),
        ["d/x/inx"]
    );
    assert_eq!(
        t.out(&["@d/x", "-maxdepth", "0", "-print", "-print0"]),
        "d/x\nd/x\0"
    );
}

#[test]
fn printf_and_ls() {
    let t = tree("printf");
    let o = t.out(&[
        "@d/a.txt",
        "-printf",
        "%f|%h|%P|%d|%y|%Y|%m|%#m|%M|%s|%k|%b|%n|%l|%S|[%-6f][%6s][%.2f][%05d][%+d]\\n",
    ]);
    assert_eq!(
        o,
        "a.txt|d||0|f|f|644|0644|-rw-r--r--|6|4|8|2||682.667|[a.txt ][     6][a.][00000][+0]\n"
    );
    let o = t.out(&[
        "@d/a.txt",
        "-printf",
        "%t|%TY-%Tm-%Td %TH:%TM|%T@|%TS|%T+|%TT\\n",
    ]);
    assert_eq!(
        o,
        "Wed Dec 31 23:59:50.0000000000 2025|2025-12-31 23:59|1767225590.0000000000|50.0000000000|2025-12-31+23:59:50.0000000000|23:59:50.0000000000\n"
    );
    let o = t.out(&["@d/a.txt", "-printf", "%a %A@ %c %C@\\n"]);
    assert!(
        o.starts_with("Wed Dec 31 23:59:50.0000000000 2025 1767225590.0000000000 "),
        "{o}"
    );
    let o = t.out(&[
        "@d/link",
        "@d/dangling",
        "@d/sub/up",
        "-printf",
        "%p %y %Y %l\\n",
    ]);
    assert_eq!(
        o,
        "d/link l f a.txt\nd/dangling l N nope\nd/sub/up l d ..\n"
    );
    let o = t.out(&["@d/sub/zero", "-printf", "%u %g %U %G %D %i\\n"]);
    assert_eq!(o.split(' ').count(), 6);
    assert_eq!(t.out(&["@d/a.txt", "-printf", "a\\cb\\n"]), "a");
    assert_eq!(
        t.out(&["@d/a.txt", "-printf", "\\101\\t\\0\\\\\\a\\b\\f\\r\\v%%"]),
        "A\t\0\\\x07\x08\x0c\r\x0b%"
    );
    let (o, e, c) = t.run(&["@d/a.txt", "-printf", "%q\\q%A"]);
    assert_eq!((o.as_str(), c), ("%q\\q%A", 0));
    assert_eq!(e.lines().count(), 3, "{e}");
    let ls = t.out(&["@d/link", "@d/empty", "-ls"]);
    let l: Vec<&str> = ls.lines().collect();
    assert!(
        l[0].contains(" lrwxrwxrwx   1 ") && l[0].ends_with(" Dec 31 23:51 d/link -> a.txt"),
        "{ls}"
    );
    assert!(l[1].contains(" drwx") && l[1].ends_with(" d/empty"), "{ls}");
    let old = t.out(&["@d/sub/deep/er/leaf.txt", "-ls"]);
    assert!(
        old.ends_with(" Nov 27  2024 d/sub/deep/er/leaf.txt\n"),
        "{old}"
    );
}

#[test]
fn output_files() {
    let t = tree("files");
    let f1 = t.p("o1");
    let f2 = t.p("o2");
    let f3 = t.p("o3");
    let f4 = t.p("o4");
    let (o, e, c) = t.run(&[
        "@d/x",
        "-fprint",
        &f1,
        "-fprint0",
        &f2,
        "-fprintf",
        &f3,
        "%f;",
        "-fls",
        &f4,
        "-fprint",
        "/dev/stderr",
    ]);
    assert_eq!((o.as_str(), e.as_str(), c), ("", "d/x\nd/x/inx\n", 0));
    let r = |p: &str| {
        std::fs::read_to_string(p)
            .unwrap()
            .replace(&format!("{}/", t.0.display()), "")
    };
    assert_eq!(r(&f1), "d/x\nd/x/inx\n");
    assert_eq!(r(&f2), "d/x\0d/x/inx\0");
    assert_eq!(r(&f3), "x;inx;");
    assert_eq!(r(&f4).lines().count(), 2);
    let (_, e, c) = t.run(&["@d", "-fprint", "@no/such/out"]);
    assert_eq!(
        (e.contains("No such file or directory"), c),
        (true, 1),
        "{e}"
    );
}

#[test]
fn exec_and_execdir() {
    let t = tree("exec");
    assert_eq!(
        t.out(&["@d/x", "-exec", "echo", "<{}>", ";"]),
        "<d/x>\n<d/x/inx>\n"
    );
    assert_eq!(
        t.out(&["@d/x", "-exec", "echo", "all", "{}", "+"]),
        "all d/x d/x/inx\n"
    );
    assert_eq!(
        t.out(&["@d/x", "-execdir", "echo", "{}", ";"]),
        "./x\n./inx\n"
    );
    assert_eq!(
        t.out(&["@d/sub/deep", "-type", "d", "-execdir", "echo", "{}", "+"]),
        "./deep\n./er\n"
    );
    // -exec … ; is a test: `false` makes the -print after it not run
    assert_eq!(t.out(&["@d/x", "-exec", "false", ";", "-print"]), "");
    let (o, e, c) = t.run(&["@d/x", "-exec", "sh", "-c", "exit 1", "x", "{}", "+"]);
    assert_eq!((o.as_str(), e.as_str(), c), ("", "", 1));
    let (_, e, c) = t.run(&["@d/x/inx", "-exec", "no-such-command-gvnix", ";"]);
    assert_eq!(
        (
            e.contains("‘no-such-command-gvnix’: No such file or directory"),
            c
        ),
        (true, 0),
        "{e}"
    );
    let (_, e, c) = t.run(&["@d/x/inx", "-exec", "sh", "-c", "kill -9 $$", ";"]);
    assert_eq!((e.contains("terminated by signal 9"), c), (true, 0), "{e}");
    let (_, e, c) = t.run(&["@d/x/inx", "-exec", "sh", "-c", "kill -9 $$", "{}", "+"]);
    assert_eq!((e.contains("terminated by signal 9"), c), (true, 1), "{e}");
}

#[test]
fn delete() {
    let t = tree("delete");
    assert_eq!(
        t.out(&["@d/sub", "-name", "*.bin", "-delete", "-print"]),
        "d/sub/big.bin\n"
    );
    assert!(!t.0.join("d/sub/big.bin").exists());
    let (_, e, c) = t.run(&["@d/sub", "-name", "deep", "-delete"]);
    assert_eq!(
        (
            e.contains("cannot delete") && e.contains("Directory not empty"),
            c
        ),
        (true, 1),
        "{e}"
    );
    assert_eq!(t.out(&["@d/sub/deep", "-delete"]), "");
    assert!(!t.0.join("d/sub/deep").exists());
}

#[test]
fn symlinks_and_loops() {
    let t = tree("links");
    assert_eq!(t.out(&["@d/link"]), "d/link\n");
    assert_eq!(t.out(&["-H", "@d/link", "-type", "f"]), "d/link\n");
    assert_eq!(t.out(&["-L", "@d/link", "-type", "f"]), "d/link\n");
    assert_eq!(t.out(&["-L", "@d/dangling", "-type", "l"]), "d/dangling\n");
    // up is d itself (not on the path from d/sub): walked; up/sub is d/sub again
    let (o, e, c) = t.run(&["-L", "@d/sub", "-name", "up"]);
    assert_eq!(o, "d/sub/up\n");
    assert!(e.contains("File system loop detected; ‘d/sub/up/sub’ is part of the same file system loop as ‘d/sub’."), "{e}");
    assert_eq!(c, 1);
    let (o, e, c) = t.run(&["@d", "-follow", "-name", "inx"]);
    assert_eq!(o, "d/x/inx\n");
    assert_eq!(
        e,
        "find: File system loop detected; ‘d/sub/up’ is part of the same file system loop as ‘d’.\n"
    );
    assert_eq!(c, 1);
    assert_eq!(t.lines(&["@d", "-xdev", "-name", "inx"]), ["d/x/inx"]);
}

#[test]
fn errors() {
    let t = tree("errors");
    let (o, e, c) = t.run(&["@nope", "@d/x/inx"]);
    assert_eq!(
        (o.as_str(), e.as_str(), c),
        ("d/x/inx\n", "find: ‘nope’: No such file or directory\n", 1)
    );
    let (_, e, c) = t.run(&[""]);
    assert_eq!(
        (e.as_str(), c),
        ("find: ‘’: No such file or directory\n", 1)
    );
    let (_, e, c) = t.run(&["@d", "-newer", "@missing"]);
    assert_eq!(
        (e.as_str(), c),
        ("find: ‘missing’: No such file or directory\n", 1)
    );
    let (_, e, c) = t.run(&["@d", "-samefile", "@missing"]);
    assert_eq!(
        (e.as_str(), c),
        ("find: ‘missing’: No such file or directory\n", 1)
    );
    let (_, e, c) = t.run(&["@d", "-user", "no-such-user-gvnix"]);
    assert_eq!(
        (e.as_str(), c),
        (
            "find: ‘no-such-user-gvnix’ is not the name of a known user\n",
            1
        )
    );
    let (_, e, c) = t.run(&["@d", "-group", "no-such-group-gvnix"]);
    assert_eq!(
        (e.as_str(), c),
        (
            "find: ‘no-such-group-gvnix’ is not the name of an existing group\n",
            1
        )
    );
    let (_, e, c) = t.run(&["@d", "-name", "x", "@d/a.txt"]);
    assert_eq!(c, 1);
    assert!(
        e.ends_with("find: possible unquoted pattern after predicate `-name'?\n"),
        "{e}"
    );
    let (_, e, c) = t.run(&["@d", "-name", "x", "no-such-word"]);
    assert_eq!(
        (e.as_str(), c),
        ("find: paths must precede expression: `no-such-word'\n", 1)
    );
    let (_, e, _) = t.run(&["@d/a.txt", "-perm", "/0"]);
    assert!(e.contains("mode pattern /0"), "{e}");
    // an unreadable directory is printed, reported, and the walk goes on
    use std::os::unix::fs::PermissionsExt;
    if !gvnix_test::nix::unistd::geteuid().is_root() {
        std::fs::create_dir(t.0.join("d/locked")).unwrap();
        std::fs::create_dir_all(t.0.join("d/noexec/in")).unwrap();
        std::fs::set_permissions(t.0.join("d/locked"), std::fs::Permissions::from_mode(0o000))
            .unwrap();
        std::fs::set_permissions(t.0.join("d/noexec"), std::fs::Permissions::from_mode(0o600))
            .unwrap();
        let (o, e, c) = t.run(&["@d/locked", "@d/noexec", "-maxdepth", "1"]);
        assert_eq!(o, "d/locked\nd/noexec\nd/noexec/in\n");
        assert_eq!(
            e,
            "find: ‘d/locked’: Permission denied\nfind: ‘d/noexec/in’: Permission denied\n"
        );
        assert_eq!(c, 1);
        let (o, _, _) = t.run(&["@d/noexec", "-type", "d"]);
        assert_eq!(o, "d/noexec\n");
        let (_, e, _) = t.run(&["@d/locked", "-empty"]);
        assert!(e.contains("Permission denied"), "{e}");
        let (o, e, c) = t.run(&["@d/noexec", "-ignore_readdir_race", "-size", "-1"]);
        assert_eq!((o.as_str(), c), ("", 1), "{e}");
    }
}

/// find 0.2.0: below a start point the walk goes by directory handle. 400 levels of a
/// 20-byte name (an 8.4 KB path, past `PATH_MAX`), made with `mkdirat`/`openat` because the
/// tests run in parallel: found, measured and deleted like a shallow tree. By path, the
/// stat and the delete failed with ENAMETOOLONG.
#[cfg(target_os = "linux")]
#[test]
fn a_tree_deeper_than_path_max_is_walked_and_deleted() {
    use gvnix_test::nix::fcntl::{AT_FDCWD, OFlag, openat};
    use gvnix_test::nix::sys::stat::{Mode, mkdirat};
    use std::io::Write as _;
    const NAME: &str = "level-directory-0123";
    const LEVELS: usize = 400;
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("find-deep-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("B")).unwrap();
    let t = Tree(root.clone());
    let top = openat(
        AT_FDCWD,
        &root.join("B"),
        OFlag::O_RDONLY | OFlag::O_DIRECTORY,
        Mode::empty(),
    )
    .unwrap();
    let mut stack = vec![top];
    for _ in 0..LEVELS {
        let here = stack.last().unwrap();
        mkdirat(here, NAME, Mode::from_bits_truncate(0o700)).unwrap();
        let next = openat(
            here,
            NAME,
            OFlag::O_RDONLY | OFlag::O_DIRECTORY,
            Mode::empty(),
        )
        .unwrap();
        stack.push(next);
    }
    let leaf = openat(
        stack.last().unwrap(),
        "leaf",
        OFlag::O_CREAT | OFlag::O_WRONLY,
        Mode::from_bits_truncate(0o600),
    )
    .unwrap();
    std::fs::File::from(leaf).write_all(&[b'z'; 5000]).unwrap();
    drop(stack);
    assert!(t.p("B").len() + LEVELS * (NAME.len() + 1) > 4096);
    assert_eq!(
        t.out(&["@B", "-name", "leaf", "-printf", "%s %d\n"]),
        format!("5000 {}\n", LEVELS + 1)
    );
    assert_eq!(
        t.out(&["@B", "-type", "d", "-printf", "x"]).len(),
        LEVELS + 1
    );
    // -execdir runs in the leaf's directory by descriptor (fchdir, find 0.2.0): by path, the
    // chdir into an 8 KB path failed with ENAMETOOLONG
    assert_eq!(
        t.out(&["@B", "-name", "leaf", "-execdir", "wc", "-c", "{}", ";"]),
        "5000 ./leaf\n"
    );
    // -delete implies -depth: the leaf, then each level from the bottom, then B
    assert_eq!(t.out(&["@B", "-delete"]), "");
    assert!(!root.join("B").exists(), "the deep tree was not deleted");
}

/// find 0.2.0: while `find t` walks, another thread keeps exchanging each directory `t/aK`
/// with a link to `../victim`. A walk by handle cannot be led outside `t`: a name is
/// stat'ed and opened relative to the directory it was listed in, and opened with
/// `O_NOFOLLOW`. The victim's file must never be printed (GNU: never either).
#[test]
fn a_directory_swapped_for_a_link_is_not_followed() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    const PAIRS: usize = 300;
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("find-race-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("t")).unwrap();
    std::fs::create_dir_all(root.join("victim")).unwrap();
    std::fs::write(root.join("victim/VICTIM"), b"x").unwrap();
    for k in 0..PAIRS {
        std::fs::create_dir(root.join(format!("t/a{k}"))).unwrap();
        std::fs::write(root.join(format!("t/a{k}/f")), b"x").unwrap();
        std::os::unix::fs::symlink("../victim", root.join(format!("t/s{k}"))).unwrap();
    }
    let t = Tree(root.clone());
    let stop = Arc::new(AtomicBool::new(false));
    let th = {
        let stop = stop.clone();
        let tr = root.join("t");
        std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                for k in 0..PAIRS {
                    let (a, s) = (tr.join(format!("a{k}")), tr.join(format!("s{k}")));
                    let _ = std::fs::rename(&a, tr.join("hold"));
                    let _ = std::fs::rename(&s, &a);
                    let _ = std::fs::rename(tr.join("hold"), &s);
                }
            }
        })
    };
    let mut seen = Vec::new();
    for _ in 0..40 {
        seen.push(t.run(&["@t", "-name", "VICTIM"]));
    }
    stop.store(true, Ordering::Relaxed);
    th.join().unwrap();
    for (out, err, _) in &seen {
        assert!(
            !out.contains("VICTIM"),
            "a file outside the tree was found:\n{out}{err}"
        );
    }
}
