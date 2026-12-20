//! In-process tests of the listing and the formatter (G3), on a tree with pinned times.
//! The expected texts are GNU 9.4's for the same tree (the review probe compares the two
//! in the reference container); `GVNIX_LS_BLESS=1` prints the current outputs instead.

use applet_ls::Ls;
use gvnix_applet_api::testing::run_env;
use std::path::{Path, PathBuf};

const R: i64 = 1_766_658_600; // 2025-12-25 10:30 UTC: recent for the pinned 2026-01-01
const O: i64 = 1_592_222_400; // 2020-06-15 12:00: old

fn pin(p: &Path, atime: i64, mtime: i64) {
    use gvnix_test::nix::sys::stat::{UtimensatFlags, utimensat};
    use gvnix_test::nix::sys::time::TimeSpec;
    let at = TimeSpec::new(atime, 0);
    let mt = TimeSpec::new(mtime, 0);
    utimensat(
        gvnix_test::nix::fcntl::AT_FDCWD,
        p,
        &at,
        &mt,
        UtimensatFlags::NoFollowSymlink,
    )
    .expect("utimensat");
}

/// Every timestamp of the tree, pinned. Called again before each case.
///
/// The mtimes are pinned to the fixed dates R and O; the atimes are pinned to one
/// `now + 5 s` taken at the start of the call, not to a fixed past date: a relatime
/// filesystem refreshes an inode's atime on read unless the atime is newer than both
/// the mtime and the ctime and less than a day old (job 355: with TMPDIR on the root
/// ext4 `rw,relatime`, something read the tree between `pin_all` and the `-u` listing
/// and the refreshed atime reordered it; a past atime is always older than a day).
/// `now + 5 s` beats the ctime `utimensat` itself sets, is newer than every mtime here
/// and equal for the whole `R` group, so the `-u` case keeps its exact expected order
/// on any filesystem, whatever reads happen around it.
fn pin_all(root: &Path) {
    let secs: i64 = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("system time")
        .as_secs()
        .try_into()
        .expect("system time fits i64");
    // the atime pin: now + 5 s, ahead of the ctime `utimensat` itself sets
    let now = secs + 5;
    let d = root.join("d");
    for p in [
        "d/a.txt",
        "d/run.sh",
        "d/.hidden",
        "d/sp ace",
        "d/new\nline",
        "d/v10",
        "d/v9",
        "f.txt",
        "d/sub/x",
    ] {
        pin(&root.join(p), now, R);
    }
    // b.log and sub keep an old atime: the `-u` case expects them last
    pin(&root.join("d/b.log"), O, O);
    for p in ["d/link", "d/dangling", "d/dirlink"] {
        pin(&root.join(p), now, R);
    }
    pin(&root.join("d/sub"), O, O);
    pin(&root.join("e"), now, R);
    pin(&d, now, R);
}

struct Tree(PathBuf);

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn tree() -> Tree {
    use std::os::unix::fs::PermissionsExt;
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let root = std::env::temp_dir().join(format!(
        "gvnix-ls-test-{}-{}",
        std::process::id(),
        N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let d = root.join("d");
    std::fs::create_dir_all(d.join("sub")).unwrap();
    std::fs::create_dir_all(root.join("e")).unwrap();
    let w = |p: &str, c: &[u8]| std::fs::write(root.join(p), c).unwrap();
    w("d/a.txt", b"hello\n");
    w("d/b.log", b"0123456789");
    w("d/run.sh", b"#!/bin/sh\n");
    std::fs::set_permissions(d.join("run.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
    w("d/sub/x", b"x");
    w("d/.hidden", b"h");
    w("d/sp ace", b"s");
    w("d/new\nline", b"n");
    w("d/v10", b"");
    w("d/v9", b"");
    w("f.txt", b"f");
    std::os::unix::fs::symlink("a.txt", d.join("link")).unwrap();
    std::os::unix::fs::symlink("missing", d.join("dangling")).unwrap();
    std::os::unix::fs::symlink("sub", d.join("dirlink")).unwrap();
    // explicit modes: the umask must not decide the expected text
    for (p, m) in [
        ("d", 0o755),
        ("d/sub", 0o755),
        ("e", 0o755),
        ("d/run.sh", 0o755),
    ] {
        std::fs::set_permissions(root.join(p), std::fs::Permissions::from_mode(m)).unwrap();
    }
    for p in [
        "d/a.txt",
        "d/b.log",
        "d/sub/x",
        "d/.hidden",
        "d/sp ace",
        "d/new\nline",
        "d/v10",
        "d/v9",
        "f.txt",
    ] {
        std::fs::set_permissions(root.join(p), std::fs::Permissions::from_mode(0o644)).unwrap();
    }
    pin_all(&root);
    Tree(root)
}

fn ls(t: &Tree, args: &[&str], env: &[(&str, &str)]) -> (String, String, u8) {
    let root = t.0.to_string_lossy().into_owned(); // lint: allow(lossy) test paths are ASCII
    let args: Vec<String> = args.iter().map(|a| a.replace("{r}", &root)).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut e = vec![("TZ", "UTC")];
    e.extend_from_slice(env);
    let o = run_env::<Ls>(&args, b"", &e);
    let norm = |b: &[u8]| String::from_utf8_lossy(b).replace(&root, "{r}"); // lint: allow(lossy) test output
    (norm(&o.stdout), norm(&o.stderr), o.code)
}

include!("common/listing_cases.rs");

#[test]
fn listings() {
    let t = tree();
    let bless = std::env::var_os("GVNIX_LS_BLESS").is_some();
    let mut fails = Vec::new();
    for (args, env, want_out, want_err, want_code) in CASES {
        pin_all(&t.0);
        // job 360: read one R-group file between the pin and the listing. On a relatime
        // filesystem a read refreshes the atime unless it is newer than the ctime
        // `utimensat` set; pinned to `now + 5 s` it stays ahead, so the `-u` case keeps
        // its order whatever reads happen around it (with a plain `now` pin the read
        // refreshes it past the group and reorders `-u` - the job 355 flake).
        std::fs::read(t.0.join("d/run.sh")).unwrap();
        let (out, err, code) = ls(&t, args, env);
        if bless {
            println!("BLESS ({args:?}, {env:?}, {out:?}, {err:?}, {code}),");
            continue;
        }
        if (out.as_str(), err.as_str(), code) != (*want_out, *want_err, *want_code) {
            fails.push(format!("ls {args:?}:\n  want {want_out:?} {want_err:?} {want_code}\n  got  {out:?} {err:?} {code}"));
        }
    }

    // job 355: every tree above pins the atimes and the mtimes to the same pattern, so
    // no golden above can tell a `-u` sorted by atime from one sorted by mtime (a plant
    // swapping the sort key passes the loop above). A two-file tree whose two orders
    // disagree: p is older by mtime, newer by atime; q the reverse.
    let kroot = std::env::temp_dir().join(format!("gvnix-ls-key-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&kroot);
    std::fs::create_dir_all(&kroot).unwrap();
    let kt = Tree(kroot.clone());
    std::fs::write(kt.0.join("p"), b"p").unwrap();
    std::fs::write(kt.0.join("q"), b"q").unwrap();
    let secs: i64 = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("system time")
        .as_secs()
        .try_into()
        .expect("system time fits i64");
    // the atime pin: now + 5 s, ahead of the ctime `utimensat` sets
    let now = secs + 5;
    pin(&kt.0.join("p"), now, O); // atime newer, mtime older
    pin(&kt.0.join("q"), O, now); // atime older, mtime newer
    let (out, err, code) = ls(&kt, &["-u", "{r}"], &[("LC_ALL", "C.UTF-8")]);
    assert!(
        (out.as_str(), err.as_str(), code) == ("p\nq\n", "", 0),
        "-u did not sort by access time (p has the newer atime):\n  got {out:?} {err:?} {code}",
    );
    let (out, err, code) = ls(&kt, &["-t", "{r}"], &[("LC_ALL", "C.UTF-8")]);
    assert!(
        (out.as_str(), err.as_str(), code) == ("q\np\n", "", 0),
        "-t did not sort by modification time (q has the newer mtime):\n  got {out:?} {err:?} {code}",
    );

    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

/// ls 0.1.7: below an operand, entries are stat'ed and directories opened through the
/// open directory above them. A tree deeper than `PATH_MAX` (400 levels of 20 bytes) is
/// listed to the bottom; GNU ls, which builds each path, says "File name too long" there.
#[cfg(target_os = "linux")]
#[test]
fn a_tree_deeper_than_path_max_is_listed() {
    use gvnix_test::nix::fcntl::{AT_FDCWD, OFlag, openat};
    use gvnix_test::nix::sys::stat::{Mode, mkdirat};
    use std::io::Write as _;
    const NAME: &str = "level-directory-0123";
    const LEVELS: usize = 400;
    let root = std::env::temp_dir().join(format!("ls-deep-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("B")).unwrap();
    let t = Tree(root.clone());
    let mut stack = vec![
        openat(
            AT_FDCWD,
            &root.join("B"),
            OFlag::O_RDONLY | OFlag::O_DIRECTORY,
            Mode::empty(),
        )
        .unwrap(),
    ];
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
    let (out, err, code) = ls(&t, &["-lR", "{r}/B"], &[("LC_ALL", "C.UTF-8")]);
    assert_eq!((err.as_str(), code), ("", 0));
    assert_eq!(
        out.matches(" leaf\n").count(),
        1,
        "the bottom was not listed"
    );
    assert!(out.contains(" 5000 "), "the leaf was not stat'ed");
    assert_eq!(
        out.matches(":\n").count(),
        LEVELS + 1,
        "a level was skipped"
    );
}

/// ls 0.1.7: while `ls -R t` runs, another thread keeps exchanging each directory `t/aK`
/// with a link to `../victim`. Opened through `t`'s handle with `O_NOFOLLOW`, a swapped-in
/// link is never entered: the victim's file is never listed.
#[test]
fn a_directory_swapped_for_a_link_is_not_entered() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    const PAIRS: usize = 300;
    let root = std::env::temp_dir().join(format!("ls-race-{}", std::process::id()));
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
        seen.push(ls(&t, &["-R", "{r}/t"], &[("LC_ALL", "C.UTF-8")]));
    }
    stop.store(true, Ordering::Relaxed);
    th.join().unwrap();
    for (out, err, _) in &seen {
        assert!(
            !out.contains("VICTIM"),
            "a file outside the tree was listed:\n{out}{err}"
        );
    }
}

/// GNU's file-operand group is wide for **every** command-line operand: `gobble_file` widens
/// each column it pads for each one (ls.c:3615-3685), and `extract_dirs_from_files`
/// (ls.c:3741) moves the operands that are directories out of the group afterwards without
/// undoing it — only `clear_files` (ls.c:3255-3269) does, and that runs per directory listing
/// (ls.c:3026), never before the file group. A golden cannot pin the rule: the widths come
/// from a directory's block and link counts and from its inode, which belong to the file
/// system, so a recorded case would be a snapshot of the machine that recorded it (the
/// `ls-widen-*` goldens pin only the size column, which a fixture does control). This test
/// reads the numbers from its own fixture and states what they force.
#[cfg(unix)]
#[test]
fn the_file_operand_group_is_wide_for_the_directory_operands() {
    use std::io::{Seek, SeekFrom, Write};
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let root = std::env::temp_dir().join(format!(
        "gvnix-ls-widen-{}-{}",
        std::process::id(),
        N.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
    ));
    let _ = std::fs::remove_dir_all(&root);
    let d = root.join("d");
    // 12 subdirectories: `st_nlink` is 14, two columns where the file's is one. Entry names
    // long enough, and many enough, that the directory cannot fit in one block: its `st_size`
    // and `st_blocks` then need more columns than the file's.
    std::fs::create_dir_all(&d).unwrap();
    for k in 0..12 {
        std::fs::create_dir(d.join(format!("sub-dir-{k:02}", k = k))).unwrap();
    }
    for k in 0..60 {
        std::fs::write(
            d.join(format!(
                "an-entry-whose-name-is-long-enough-to-grow-it-{k:02}",
                k = k
            )),
            b"",
        )
        .unwrap();
    }
    // a sparse 1 GiB file *inside* the directory: the file group must not borrow the widths
    // of what a directory contains, only the widths of the directory operand itself
    {
        let mut big = std::fs::File::create(d.join("big")).unwrap();
        big.seek(SeekFrom::Start(1 << 30)).unwrap();
        big.write_all(&[0]).unwrap();
    }
    std::fs::write(root.join("f.txt"), b"x").unwrap();
    // explicit modes: the umask must not decide the expected text
    for p in [root.join("f.txt"), d.join("big")] {
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
    }
    // the numbers the padded columns print, as the file system reports them
    let num = |p: PathBuf| -> (u64, u64, u64, u64, u64, u64) {
        let s = std::fs::metadata(&p).unwrap();
        (
            s.ino(),
            // 1K blocks, rounded up: what run.rs puts in the `blocks` field
            s.blocks().div_ceil(2),
            s.nlink(),
            s.size(),
            s.uid() as u64,
            s.gid() as u64,
        )
    };
    let f = num(root.join("f.txt"));
    let e = num(d.clone());
    let w = |n: u64| -> usize { n.to_string().len() };
    let cell = |v: u64, wd: usize| -> String {
        // right-aligned in `wd` columns, as the padded columns are
        let t = v.to_string();
        let p = " ".repeat(wd - t.len());
        format!("{p}{t}", p = p, t = t)
    };
    // what one row of the file group starts with: the inode, the blocks, the mode, the
    // link count, the ids and the size, each in its own column
    let head = |ws: (usize, usize, usize, usize, usize, usize),
                v: (u64, u64, u64, u64, u64, u64)|
     -> String {
        format!(
            "{ino} {blk} -rw-r--r-- {nl} {uid} {gid} {sz} ",
            ino = cell(v.0, ws.0),
            blk = cell(v.1, ws.1),
            nl = cell(v.2, ws.2),
            sz = cell(v.3, ws.3),
            uid = cell(v.4, ws.4),
            gid = cell(v.5, ws.5),
        )
    };
    // The fixture must force the two columns it can force on any file system: the size
    // (a directory occupies at least a block) and the link count (12 subdirectories).
    // Whether the block count differs depends on how the file system grows a directory:
    // the assertion below still states the width it must have (the maximum of the two),
    // and the block and inode columns are additionally compared with the reference live,
    // in the `ls-i-s-widen-live` case.
    assert!(
        w(e.3) > w(f.3) && w(e.2) > w(f.2),
        "the fixture must force the size and link count columns: size {e3} vs {f3}, \
         nlink {e2} vs {f2}",
        e3 = w(e.3),
        f3 = w(f.3),
        e2 = w(e.2),
        f2 = w(f.2),
    );
    let t = Tree(root.clone());
    let (out, err, code) = ls(&t, &["-lnis", "{r}/f.txt", "{r}/d"], &[]);
    assert_eq!((err.as_str(), code), ("", 0));
    let wide = head(
        (
            w(f.0).max(w(e.0)),
            w(f.1).max(w(e.1)),
            w(f.2).max(w(e.2)),
            w(f.3).max(w(e.3)),
            w(f.4).max(w(e.4)),
            w(f.5).max(w(e.5)),
        ),
        f,
    );
    let line = out.lines().next().unwrap_or("");
    assert!(
        line.starts_with(&wide),
        "the file operand's row is not wide for the directory operand:\n{line}\nwant: {wide}",
    );
    // the same file operand alone: its own widths, which the fixture makes narrower
    let (alone, err, code) = ls(&t, &["-lnis", "{r}/f.txt"], &[]);
    assert_eq!((err.as_str(), code), ("", 0));
    let own = head((w(f.0), w(f.1), w(f.2), w(f.3), w(f.4), w(f.5)), f);
    assert!(
        alone.lines().next().unwrap_or("").starts_with(&own),
        "a file operand alone was padded anyway:\n{alone}",
    );
}
