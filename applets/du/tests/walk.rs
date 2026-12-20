//! In-process tests of the walk (G3, card §7): the same tree, every flag group, the
//! expected text being GNU du 9.4's for that tree — captured in the reference container
//! (`gvnix-gnu-ref`) with the same entry-creation order, and re-checked here through the
//! rows this file pins. Paths are absolute (the tests run in parallel); the root prefix is
//! cut from the output, so the expectations read as GNU's do.

use applet_du::Du;
use gvnix_applet_api::testing::run_env;
use gvnix_test::nix::fcntl::AT_FDCWD;
use std::path::{Path, PathBuf};

/// 2025-12-25 10:30 UTC: "recent" for the pinned clock (06 §2). O and T are older, so a
/// directory's `--time` is visibly the maximum of its subtree, not its own.
const R: i64 = 1_766_658_600;
const O: i64 = 1_592_222_400; // 2020-06-15 12:00
const T: i64 = 1_704_164_645; // 2024-01-02 03:04

fn pin(p: &Path, secs: i64) {
    use gvnix_test::nix::sys::stat::{UtimensatFlags, utimensat};
    use gvnix_test::nix::sys::time::TimeSpec;
    let t = TimeSpec::new(secs, 0);
    utimensat(AT_FDCWD, p, &t, &t, UtimensatFlags::NoFollowSymlink).expect("utimensat");
}

struct Tree(PathBuf);

impl Drop for Tree {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(
            self.0.join("noread"),
            std::fs::Permissions::from_mode(0o755),
        );
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Tree {
    fn p(&self, rel: &str) -> String {
        self.0.join(rel).to_string_lossy().into_owned()
    }

    /// GNU's rows (as captured) in the order this file system's walk gives them. fts walks
    /// without a comparison function, so du prints in `readdir` order, and on ext4 that is a
    /// hash of the names with a seed of each file system's own: the order of a capture is one
    /// disk's, not du's (CI's TMPDIR moved disks on 2026-12-05 and the order changed). Rows
    /// stay exact; only their order is taken from the file system. Each operand's rows
    /// (a run of rows with the same first path component) keep their place; within one, a
    /// path comes after everything below it, and siblings come in `readdir` order.
    fn in_walk_order(&self, rows: &str) -> String {
        let path = |l: &str| {
            l.rsplit('\t')
                .next()
                .unwrap()
                .trim_end_matches('/')
                .to_string()
        };
        let key = |p: &str| -> Vec<usize> {
            let mut dir = self.0.clone();
            let mut k = Vec::new();
            for c in p.split('/') {
                let names: Vec<_> = std::fs::read_dir(&dir)
                    .unwrap()
                    .map(|e| e.unwrap().file_name())
                    .collect();
                k.push(names.iter().position(|n| n.to_str() == Some(c)).unwrap());
                dir.push(c);
            }
            k
        };
        let lines: Vec<&str> = rows.lines().collect();
        let mut out = String::new();
        let mut i = 0;
        while i < lines.len() {
            let top = |l: &str| path(l).split('/').next().unwrap().to_string();
            let mut j = i + 1;
            while j < lines.len() && top(lines[j]) == top(lines[i]) {
                j += 1;
            }
            let mut group: Vec<(Vec<usize>, &str)> = lines[i..j]
                .iter()
                .map(|l| (if j - i > 1 { key(&path(l)) } else { Vec::new() }, *l))
                .collect();
            group.sort_by(|(a, _), (b, _)| {
                match a.iter().zip(b).find(|(x, y)| x != y) {
                    Some((x, y)) => x.cmp(y),
                    // one is below the other: the deeper one first
                    None => b.len().cmp(&a.len()),
                }
            });
            for (_, l) in group {
                out.push_str(l);
                out.push('\n');
            }
            i = j;
        }
        out
    }

    /// Runs `du` with `args`, where `@x` is the tree path `x`; the root prefix is cut from
    /// what it printed.
    fn run(&self, args: &[&str]) -> (String, String, u8) {
        let owned: Vec<String> = args
            .iter()
            .map(|a| match a.strip_prefix('@') {
                Some(r) => self.p(r),
                None => a.to_string(),
            })
            .collect();
        let refs: Vec<&str> = owned.iter().map(String::as_str).collect();
        let o = run_env::<Du>(&refs, b"", &[("TZ", "UTC"), ("LC_ALL", "C.UTF-8")]);
        let cut =
            |b: &[u8]| String::from_utf8_lossy(b).replace(&format!("{}/", self.0.display()), "");
        (cut(&o.stdout), cut(&o.stderr), o.code)
    }
}

/// The tree. Both GNU and gvnix print in `readdir` order (pitfall 1), which on ext4 is a
/// per-file-system name hash, not creation order: expectations go through
/// [`Tree::in_walk_order`].
fn tree() -> Tree {
    use std::os::unix::fs::PermissionsExt;
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let root = std::env::temp_dir().join(format!(
        "gvnix-du-test-{}-{}",
        std::process::id(),
        N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let mk = |p: &str| std::fs::create_dir_all(PathBuf::from(&root).join(p)).unwrap();
    let w = |p: &str, b: &[u8]| std::fs::write(PathBuf::from(&root).join(p), b).unwrap();
    let link = |t: &str, l: &str| {
        std::os::unix::fs::symlink(t, PathBuf::from(&root).join(l)).unwrap();
    };

    mk("d");
    w("d/a.txt", b"hello\n");
    w("d/b.log", b"0123456789");
    w("d/empty", b"");
    mk("d/sub");
    w("d/sub/c.txt", b"abc");
    mk("d/deeper");
    w("d/deeper/q", b"qq");
    mk("e");
    w("e/f", b"ff");
    mk("e/sub2");
    w("e/sub2/g", b"ggg");
    mk("h");
    w("h/one", b"hello world");
    std::fs::hard_link(
        PathBuf::from(&root).join("h/one"),
        PathBuf::from(&root).join("h/two"),
    )
    .unwrap();
    w("f1.txt", b"hello world");
    link("f1.txt", "link-to-f1");
    link("nope", "dangling");
    link("loop", "loop");
    link(".", "cyc");
    w("pats", b"a.txt\n# comment\n\nsub\n");
    w(
        "list",
        format!(
            "{}\0{}\0",
            root.join("d").display(),
            root.join("e").display()
        )
        .as_bytes(),
    );
    w(
        "list0",
        format!(
            "{}\0\0{}\0",
            root.join("d").display(),
            root.join("e").display()
        )
        .as_bytes(),
    );
    mk("noread");
    w("noread/x", b"xxxx");
    mk("emptydir");

    // every time pinned, then the exceptions
    for e in walk(&root) {
        pin(&e, R);
    }
    for (p, s) in [
        ("d", T),
        ("d/a.txt", T),
        ("d/sub", O),
        ("d/sub/c.txt", O),
        ("d/deeper", O),
        ("d/deeper/q", O),
        ("e/sub2", T),
    ] {
        pin(&PathBuf::from(&root).join(p), s);
    }
    std::fs::set_permissions(
        PathBuf::from(&root).join("noread"),
        std::fs::Permissions::from_mode(0o000),
    )
    .unwrap();
    Tree(root)
}

/// Every path under `root`: a directory after its contents, so pinning a directory's time
/// is not undone by creating what is in it.
fn walk(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() && !p.is_symlink() {
                stack.push(p.clone());
            }
            out.push(p);
        }
        if d != root {
            out.push(d);
        }
    }
    out
}

#[test]
fn the_default_walk_is_postorder_and_children_before_their_parent() {
    let t = tree();
    let (out, err, code) = t.run(&["@d"]);
    assert_eq!(out, t.in_walk_order("8\td/deeper\n8\td/sub\n28\td\n"));
    assert_eq!((err.as_str(), code), ("", 0));
}

#[test]
fn a_directory_of_nothing_and_an_empty_file() {
    let t = tree();
    let (out, _, _) = t.run(&["@emptydir", "@d/empty"]);
    assert_eq!(out, t.in_walk_order("4\temptydir\n0\td/empty\n"));
}

#[test]
fn all_lists_every_entry_and_an_empty_file_counts_zero() {
    let t = tree();
    let (out, _, _) = t.run(&["-a", "@d"]);
    assert_eq!(
        out,
        t.in_walk_order("4\td/b.log\n4\td/deeper/q\n8\td/deeper\n0\td/empty\n4\td/sub/c.txt\n8\td/sub\n4\td/a.txt\n28\td\n")
    );
}

#[test]
fn summarize_is_max_depth_zero() {
    let t = tree();
    let (out, _, _) = t.run(&["-s", "@d"]);
    assert_eq!(out, "28\td\n");
    let (out2, _, _) = t.run(&["-a", "-d", "0", "@d"]);
    assert_eq!(out2, "28\td\n");
}

#[test]
fn max_depth_stops_printing_but_not_counting() {
    let t = tree();
    let (out, _, _) = t.run(&["-d", "1", "@d"]);
    assert_eq!(out, t.in_walk_order("8\td/deeper\n8\td/sub\n28\td\n"));
}

#[test]
fn total_adds_a_row_named_total_after_the_operands() {
    let t = tree();
    let (out, _, code) = t.run(&["-c", "@d", "@e"]);
    assert_eq!(
        out,
        t.in_walk_order("8\td/deeper\n8\td/sub\n28\td\n8\te/sub2\n16\te\n44\ttotal\n")
    );
    assert_eq!((code,), (0,));
}

#[test]
fn threshold_keeps_rows_by_the_size_before_scaling() {
    let t = tree();
    let (out, _, _) = t.run(&["-t", "10K", "-a", "@d"]);
    assert_eq!(out, "28\td\n");
    let (out, _, _) = t.run(&["-t", "-10K", "-a", "@d"]);
    assert_eq!(
        out,
        t.in_walk_order("4\td/b.log\n4\td/deeper/q\n8\td/deeper\n0\td/empty\n4\td/sub/c.txt\n8\td/sub\n4\td/a.txt\n")
    );
}

#[test]
fn exclude_is_unanchored_and_wildcards_cross_a_slash() {
    let t = tree();
    let (out, _, _) = t.run(&["--exclude=*.log", "-a", "@d"]);
    assert_eq!(
        out,
        t.in_walk_order(
            "4\td/deeper/q\n8\td/deeper\n0\td/empty\n4\td/sub/c.txt\n8\td/sub\n4\td/a.txt\n24\td\n"
        )
    );
    let (out, _, _) = t.run(&["--exclude=sub", "@d"]);
    assert_eq!(out, t.in_walk_order("8\td/deeper\n20\td\n"));
}

#[test]
fn exclude_from_a_file_skips_blank_lines_and_comments_are_ordinary() {
    let t = tree();
    // `# comment` is a pattern like any other, and a blank line is skipped
    // (`exclude.c:544-641`); the sizes show that only `a.txt` and `sub` vanished
    let (out, _, _) = t.run(&["-X", "@pats", "-a", "@d"]);
    assert_eq!(
        out,
        t.in_walk_order("4\td/b.log\n4\td/deeper/q\n8\td/deeper\n0\td/empty\n16\td\n")
    );
}

#[test]
fn separate_dirs_prints_each_directory_without_what_is_below_it() {
    let t = tree();
    let (out, _, _) = t.run(&["-S", "@d"]);
    assert_eq!(out, t.in_walk_order("8\td/deeper\n8\td/sub\n12\td\n"));
}

#[test]
fn inodes_counts_entries_and_resets_the_block_size() {
    let t = tree();
    let (out, _, _) = t.run(&["--inodes", "-a", "@d"]);
    assert_eq!(
        out,
        t.in_walk_order("1\td/b.log\n1\td/deeper/q\n2\td/deeper\n1\td/empty\n1\td/sub/c.txt\n2\td/sub\n1\td/a.txt\n8\td\n")
    );
}

#[test]
fn null_ends_every_record_with_nul() {
    let t = tree();
    let (out, _, _) = t.run(&["-0", "@d"]);
    assert_eq!(out, "8\td/deeper\x008\td/sub\x0028\td\x00");
}

#[test]
fn one_file_system_walks_the_whole_tree_when_it_is_one_system() {
    let t = tree();
    let (out, _, _) = t.run(&["-x", "-a", "@d"]);
    assert_eq!(
        out,
        t.in_walk_order("4\td/b.log\n4\td/deeper/q\n8\td/deeper\n0\td/empty\n4\td/sub/c.txt\n8\td/sub\n4\td/a.txt\n28\td\n")
    );
}

#[test]
fn a_hard_link_is_counted_once() {
    // pitfall 2: `h/one` and `h/two` are one inode, so the directory holds its own
    // block plus one file's; `-l` counts both links
    let t = tree();
    let (out, _, _) = t.run(&["@h"]);
    assert_eq!(out, "8\th\n");
    let (out, _, _) = t.run(&["-l", "@h"]);
    assert_eq!(out, "12\th\n");
}

#[test]
fn the_same_operand_twice_counts_once_unless_l() {
    let t = tree();
    let (out, _, _) = t.run(&["-c", "@h", "@h"]);
    assert_eq!(out, t.in_walk_order("8\th\n8\ttotal\n"));
    let (out, _, _) = t.run(&["-c", "-l", "@f1.txt", "@f1.txt"]);
    assert_eq!(out, t.in_walk_order("4\tf1.txt\n4\tf1.txt\n8\ttotal\n"));
}

#[test]
fn files0_from_reads_its_names_from_a_file() {
    let t = tree();
    let (out, err, code) = t.run(&["--files0-from", "@list"]);
    assert_eq!(
        out,
        t.in_walk_order("8\td/deeper\n8\td/sub\n28\td\n8\te/sub2\n16\te\n")
    );
    assert_eq!((err.as_str(), code), ("", 0));
}

#[test]
fn files0_from_reports_a_zero_length_name_at_its_position_and_goes_on() {
    let t = tree();
    let (out, err, code) = t.run(&["--files0-from", "@list0"]);
    assert_eq!(
        out,
        t.in_walk_order("8\td/deeper\n8\td/sub\n28\td\n8\te/sub2\n16\te\n")
    );
    assert_eq!(err, "du: list0:2: invalid zero-length file name\n");
    assert_eq!(code, 1);
}

#[test]
fn an_unreadable_directory_is_counted_and_reported() {
    // pitfall 4: the message and the partial size, exit 1
    let t = tree();
    let (out, err, code) = t.run(&["@noread"]);
    assert_eq!(out, "4\tnoread\n");
    assert_eq!(
        err,
        "du: cannot read directory 'noread': Permission denied\n"
    );
    assert_eq!(code, 1);
}

#[test]
fn a_missing_operand_is_reported_and_the_run_fails() {
    let t = tree();
    let (out, err, code) = t.run(&["@missing"]);
    assert_eq!(out, "");
    assert_eq!(
        err,
        "du: cannot access 'missing': No such file or directory\n"
    );
    assert_eq!((out.as_str(), code), ("", 1));
}

#[test]
fn a_directory_loop_is_stopped_by_the_tight_cycle_check() {
    // `cyc` is a link to `.`: with the default `-P` and one operand `hash_all` is off, so
    // `FTS_TIGHT_CYCLE_CHECK` is on (`du.c:1060`) and the second visit is not a row.
    let t = tree();
    let (out, err, code) = t.run(&["-L", "@cyc"]);
    assert_eq!(
        out,
        t.in_walk_order("8\tcyc/d/deeper\n8\tcyc/d/sub\n28\tcyc/d\n8\tcyc/e/sub2\n16\tcyc/e\n4\tcyc/emptydir\n8\tcyc/h\n4\tcyc/noread\n80\tcyc\n")
    );
    assert!(
        err.contains("du: cannot access 'cyc/loop': Too many levels of symbolic links\n"),
        "{err}"
    );
    // a dangling link has no errno in fts: the message has no `: <strerror>` part
    assert!(err.contains("du: cannot access 'cyc/dangling'\n"), "{err}");
    assert!(
        err.contains("du: cannot read directory 'cyc/noread': Permission denied\n"),
        "{err}"
    );
    assert_eq!(code, 1);
}

#[test]
fn apparent_size_uses_st_size_except_for_directories() {
    let t = tree();
    let (out, _, _) = t.run(&["-b", "-a", "@d"]);
    assert_eq!(
        out,
        t.in_walk_order("10\td/b.log\n2\td/deeper/q\n2\td/deeper\n0\td/empty\n3\td/sub/c.txt\n3\td/sub\n6\td/a.txt\n21\td\n")
    );
}

#[test]
fn the_block_size_flags_scale_what_is_printed() {
    let t = tree();
    for args in [&["-k", "@d"][..], &["-B", "1K", "@d"]] {
        let (out, _, _) = t.run(args);
        assert_eq!(
            out,
            t.in_walk_order("8\td/deeper\n8\td/sub\n28\td\n"),
            "{args:?}"
        );
    }
    let (out, _, _) = t.run(&["-m", "@d"]);
    assert_eq!(out, t.in_walk_order("1\td/deeper\n1\td/sub\n1\td\n"));
    let (out, _, _) = t.run(&["-h", "@d"]);
    assert_eq!(
        out,
        t.in_walk_order("8.0K\td/deeper\n8.0K\td/sub\n28K\td\n")
    );
    let (out, _, _) = t.run(&["--si", "@d"]);
    assert_eq!(
        out,
        t.in_walk_order("8.2k\td/deeper\n8.2k\td/sub\n29k\td\n")
    );
}

#[test]
fn time_reports_the_latest_mtime_of_the_subtree() {
    let t = tree();
    let (out, _, _) = t.run(&["--time", "@d"]);
    assert_eq!(
        out,
        t.in_walk_order(
            "8\t2020-06-15 12:00\td/deeper\n8\t2020-06-15 12:00\td/sub\n28\t2025-12-25 10:30\td\n"
        )
    );
    let (out, _, _) = t.run(&["--time", "--time-style=iso", "@d"]);
    assert_eq!(
        out,
        t.in_walk_order("8\t2020-06-15\td/deeper\n8\t2020-06-15\td/sub\n28\t2025-12-25\td\n")
    );
}

#[test]
fn the_dereference_flags_decide_which_links_are_followed() {
    let t = tree();
    for args in [
        &["@d"][..],
        &["-H", "@d"],
        &["-P", "@d"],
        &["-L", "@d"],
        &["-x", "@d"],
    ] {
        let (out, _, _) = t.run(args);
        assert_eq!(
            out,
            t.in_walk_order("8\td/deeper\n8\td/sub\n28\td\n"),
            "{args:?}"
        );
    }
}

#[test]
fn a_symlink_operand_is_printed_as_itself_unless_followed() {
    let t = tree();
    let (out, _, _) = t.run(&["@link-to-f1"]);
    assert_eq!(out, "0\tlink-to-f1\n");
    let (out, _, _) = t.run(&["-L", "@link-to-f1"]);
    assert_eq!(out, "4\tlink-to-f1\n");
}

#[test]
fn a_dangling_link_has_no_strerror_and_a_loop_has_its_own() {
    let t = tree();
    let (_, err, code) = t.run(&["-L", "@dangling"]);
    assert_eq!(err, "du: cannot access 'dangling'\n");
    assert_eq!(code, 1);
    let (_, err, code) = t.run(&["-L", "@loop"]);
    assert_eq!(
        err,
        "du: cannot access 'loop': Too many levels of symbolic links\n"
    );
    assert_eq!(code, 1);
}

#[test]
fn an_operand_keeps_its_trailing_slash_in_what_it_prints() {
    let t = tree();
    let (out, _, _) = t.run(&["@d/"]);
    assert_eq!(out, t.in_walk_order("8\td/deeper\n8\td/sub\n28\td/\n"));
    // …but only one of them: `fts_open` trims repeated trailing slashes to one before it
    // stats or prints anything, and leaves the interior ones alone (`lib/fts.c:471-477`,
    // review round 1 F3).
    for more in ["@d//", "@d///"] {
        let (same, err, code) = t.run(&[more]);
        assert_eq!(same, out, "{more}");
        assert_eq!((err.as_str(), code), ("", 0), "{more}");
    }
    let (inner, _, _) = t.run(&["@d//sub/"]);
    assert_eq!(inner, "8\td//sub/\n");
}

/// The `depth` column itself is checked in tests/golden/structured.yaml (`du-jsonl`);
/// `testing::run` calls the applet, and `--select`/`--emit` are the CLI's (04 §8).
#[test]
fn every_operand_is_measured_from_itself() {
    // walking `d/sub` gives the same rows as reaching it through `d`: the numbers start at
    // the operand, not at the file system root. `-b` is `--apparent-size --block-size=1`,
    // so what prints is the byte count itself.
    let t = tree();
    let (sub, _, _) = t.run(&["-b", "-a", "@d/sub"]);
    assert_eq!(sub, t.in_walk_order("3\td/sub/c.txt\n3\td/sub\n"));
    let (all, _, _) = t.run(&["-b", "-a", "@d"]);
    assert_eq!(
        all,
        t.in_walk_order("10\td/b.log\n2\td/deeper/q\n2\td/deeper\n0\td/empty\n3\td/sub/c.txt\n3\td/sub\n6\td/a.txt\n21\td\n")
    );
}

/// A scratch root of its own, for trees that are not `tree()`'s.
fn scratch(kind: &str) -> PathBuf {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let root = std::env::temp_dir().join(format!(
        "gvnix-du-{}-{}-{}",
        kind,
        std::process::id(),
        N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&root).unwrap();
    root
}

/// The review's `deep.sh` tree B: 400 levels of a 20-byte name, an 8.4 KB path, with a
/// 5000-byte leaf at the bottom. Every name goes in with `mkdirat`/`openat` against the
/// descriptor of its parent — no path reaching it fits, and `set_current_dir` is not an
/// option because the tests run in parallel. The walk is asked for the whole tree by its
/// short top name: below an operand it addresses nothing by path, so the depth changes
/// which descriptor it asks, not whether it can ask at all.
#[cfg(target_os = "linux")]
#[test]
fn a_tree_deeper_than_path_max_is_measured_by_descriptor() {
    use gvnix_test::nix::fcntl::{AT_FDCWD, OFlag, openat};
    use gvnix_test::nix::sys::stat::{Mode, mkdirat};
    use std::io::Write as _;

    const NAME: &str = "level-directory-0123"; // 22 bytes, as deep.sh's are
    const LEVELS: usize = 400;

    let root = scratch("deep");
    std::fs::create_dir(root.join("B")).unwrap();
    // The path of the leaf is what a `stat` by path would have to carry: longer than
    // `PATH_MAX` (4096), which is exactly where a path walk stops measuring.
    let path_len = root.join("B").display().to_string().len() + LEVELS * (NAME.len() + 1);
    assert!(path_len > 4096, "the tree is not deep enough: {path_len}");

    let top = openat(
        AT_FDCWD,
        &root.join("B"),
        OFlag::O_RDONLY | OFlag::O_DIRECTORY,
        Mode::empty(),
    )
    .expect("open B");
    let mut stack = vec![top];
    for _ in 0..LEVELS {
        let here = stack.last().unwrap();
        mkdirat(here, NAME, Mode::from_bits_truncate(0o700)).expect("mkdirat");
        stack.push(
            openat(
                here,
                NAME,
                OFlag::O_RDONLY | OFlag::O_DIRECTORY,
                Mode::empty(),
            )
            .expect("openat"),
        );
    }
    let leaf = stack.last().unwrap();
    let mut f = std::fs::File::from(
        openat(
            leaf,
            "leaf",
            OFlag::O_CREAT | OFlag::O_WRONLY | OFlag::O_TRUNC,
            Mode::from_bits_truncate(0o600),
        )
        .expect("create leaf"),
    );
    f.write_all(&vec![b'z'; 5000]).expect("write leaf");
    drop(f);

    let t = Tree(root.clone());
    // `-b` is `--apparent-size --block-size=1` and a directory's apparent size is not
    // usable (`system.h:731-736`), so the only bytes in the total are the leaf's: the deep
    // part was measured, not skipped. `deep.sh` measures the same tree as GNU `5000`.
    let (out, err, code) = t.run(&["-sb", "@B"]);
    assert_eq!((out.as_str(), err.as_str(), code), ("5000\tB\n", "", 0));
    // and every level is there: B, the levels, and the leaf
    let (out, _, _) = t.run(&["--inodes", "-s", "@B"]);
    assert_eq!(
        (out.as_str(),),
        (format!("{}\tB\n", LEVELS + 2).as_str(),),
        "the walk stopped early"
    );
    drop(t);
    // `Tree`'s Drop takes the root down; `remove_dir_all` reaches the names through
    // descriptors too, so nothing deeper than `PATH_MAX` is left in the temp directory.
    assert!(!root.exists(), "the deep tree was left behind");
}

/// The review's `race.sh`, in one process: while `du -s t` walks, another thread keeps
/// exchanging each directory `t/aK` for the link `t/sK` that points at `../victim`.
/// Measured at the path walk, 60 of 300 runs put a 48 MB file of a tree *outside* `t` into
/// the total and said nothing about it. A walk by descriptor cannot: the descriptor of `t`
/// is the boundary, `metadata_at` says what a name is at the moment it is reached, and
/// `open_dir_at` refuses a link (api-0.53, `fs.rs:70-80`). The 1000 pairs are the same
/// device as `d1..d3000` there: the exchange has to fall in the few microseconds between
/// asking what a name is and opening it, so it needs many chances per walk — which is why
/// the measured run of `race.sh` (0 of 300 after this change, 60 of 300 before) is the
/// evidence, and this test the in-repo guard of the same shape.
#[test]
fn a_directory_swapped_for_a_link_while_walking_is_not_walked_without_l() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    const PAIRS: usize = 1000;
    const RUNS: usize = 40;
    const VICTIM: usize = 1 << 20; // 1 MiB: 2048 blocks, impossible to miss

    let root = scratch("race");
    std::fs::create_dir_all(root.join("t")).unwrap();
    for k in 0..PAIRS {
        std::fs::create_dir(root.join(format!("t/a{k}"))).unwrap();
        std::os::unix::fs::symlink("../victim", root.join(format!("t/s{k}"))).unwrap();
    }
    std::fs::create_dir(root.join("victim")).unwrap();
    std::fs::write(root.join("victim/big"), vec![b'.'; VICTIM]).unwrap();

    let t = Tree(root.clone());
    let (base_out, base_err, code) = t.run(&["-s", "@t"]);
    assert_eq!(code, 0, "{base_err}");
    let base: u64 = base_out.trim().split('\t').next().unwrap().parse().unwrap();

    let stop = Arc::new(AtomicBool::new(false));
    let th = {
        let stop = stop.clone();
        let tr = root.join("t");
        std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                // three renames, no pause: the directory goes to the scratch name `hold`,
                // the link takes its place under `a`, and the directory waits in `link` for
                // the next round to move it back. No moment has both names missing.
                for k in 0..PAIRS {
                    let (a, s) = (tr.join(format!("a{k}")), tr.join(format!("s{k}")));
                    let _ = std::fs::rename(&a, tr.join("hold"));
                    let _ = std::fs::rename(&s, &a);
                    let _ = std::fs::rename(tr.join("hold"), &s);
                }
            }
        })
    };

    // the runs themselves collect what they saw; the assertions come after the exchange
    // thread has stopped, so a failure here never leaves the tree behind
    let mut seen: Vec<(String, String)> = Vec::new();
    for _ in 0..RUNS {
        let (out, err, _) = t.run(&["-s", "@t"]);
        seen.push((out, err));
    }
    stop.store(true, Ordering::Relaxed);
    th.join().expect("the exchange thread");
    drop(t);

    let mut reached = 0;
    for (out, err) in &seen {
        let n: u64 = out.trim().split('\t').next().unwrap().parse().unwrap();
        // Whatever the exchange did, the victim's 2048 blocks never join the total. A few
        // blocks may move, as one inode can be reached under two names in one walk.
        assert!(
            n < base + 1000,
            "a file outside the tree was counted: {n} > {base}\n{out}{err}"
        );
        if out != &base_out || !err.is_empty() {
            reached += 1;
        }
    }
    // If the window was never reached the test would prove nothing, so say so loudly.
    assert!(
        reached > 0,
        "the exchange never fell inside the walk ({base_out})"
    );
}
