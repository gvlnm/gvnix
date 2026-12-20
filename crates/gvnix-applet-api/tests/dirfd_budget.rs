//! api-0.66: a walk by `DirHandle` deeper than the process's descriptor limit. Its own
//! test binary, with one test, because it lowers `RLIMIT_NOFILE` for the whole process.
//! Before api-0.66 every handle held its descriptor, so this failed with `EMFILE` at about
//! level 60, where GNU's `fts` (`du -s`, `chmod -R`, `rm -r`) goes on.
#![cfg(unix)]

use gvnix_applet_api::{DirHandle, RunCtx, dirfd};
use std::ffi::OsStr;
use std::path::Path;

const DEPTH: usize = 1500;

#[test]
fn a_walk_deeper_than_the_descriptor_limit_goes_down_and_back_up() {
    // the soft limit only: the hard one stays, as `ulimit -Sn 64` would leave it
    let mut r = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: valid out-pointer; the process is this one test.
    assert_eq!(unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut r) }, 0);
    r.rlim_cur = 64;
    // SAFETY: as above; lowering the soft limit is always allowed.
    assert_eq!(unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &r) }, 0);
    // a quarter of the limit, computed on first use: 16
    assert_eq!(dirfd::limit(), 16);

    let t = tempfile::tempdir().unwrap();
    let ctx = RunCtx::new(
        t.path().to_path_buf(),
        Default::default(),
        0,
        Default::default(),
    );
    let d = OsStr::new("d");
    let mut stack: Vec<DirHandle> = vec![ctx.fs().open_dir(Path::new("."), true).unwrap()];

    // build and enter DEPTH levels, holding every handle as a walker does
    for level in 0..DEPTH {
        let top = stack.last().unwrap();
        top.create_dir_at(d, 0o755)
            .unwrap_or_else(|e| panic!("mkdir at level {level}: {e}"));
        let next = top
            .open_dir_at(d)
            .unwrap_or_else(|e| panic!("open at level {level}: {e}"));
        stack.push(next);
        assert!(dirfd::open_count() <= dirfd::limit() + 1, "level {level}");
    }
    assert_eq!(stack.len(), DEPTH + 1);
    // every level is still usable from the bottom: the shallowest closed long ago
    let (e, err) = stack[1].entries();
    assert!(err.is_none(), "{err:?}");
    assert_eq!(e.len(), 1);
    assert!(stack[1].metadata().unwrap().kind == gvnix_applet_api::prelude::FileKind::Dir);

    // keep only the deepest handle: its 1500 ancestors live on as closed nodes, and
    // reaching it again after it is closed reopens the whole run, from the root down,
    // without recursion and without holding a descriptor per level
    let deepest = stack.pop().unwrap();
    let keep_root = stack.remove(0);
    stack.clear();
    let mut fill = Vec::new();
    for i in 0..dirfd::limit() + 2 {
        let n = format!("f{i}");
        keep_root.create_dir_at(OsStr::new(&n), 0o755).unwrap();
        fill.push(keep_root.open_dir_at(OsStr::new(&n)).unwrap()); // pushes `deepest` out
    }
    let (e, err) = deepest.entries();
    assert!(err.is_none() && e.is_empty(), "{err:?}");
    assert!(dirfd::open_count() <= dirfd::limit() + 1);
    // rebuild the stack the slow way for the climb below
    drop(deepest);
    drop(fill);
    for i in 0..dirfd::limit() + 2 {
        keep_root
            .remove_at(OsStr::new(&format!("f{i}")), true)
            .unwrap();
    }
    stack.push(keep_root);
    for _ in 0..DEPTH {
        let next = stack.last().unwrap().open_dir_at(d).unwrap();
        stack.push(next);
    }

    // climb back as `rm -r` does: list a level, remove it from its parent while its own
    // handle is still alive (rm's order), then let it go. Each parent is opened again
    // through `..` of the child it just finished, so the climb costs O(depth) opens; it
    // was O(depth²) before the child hint (4000 levels: 22 s instead of 0.36 s).
    let before = dirfd::reopen_count();
    while stack.len() > 1 {
        let child = stack.pop().unwrap();
        let (left, err) = child.entries();
        assert!(err.is_none() && left.is_empty(), "{err:?} {}", left.len());
        let parent = stack.last().unwrap();
        parent
            .remove_at(d, true)
            .unwrap_or_else(|e| panic!("rmdir at level {}: {e}", stack.len()));
        drop(child);
        assert!(dirfd::open_count() <= dirfd::limit() + 1);
    }
    let reopened = dirfd::reopen_count() - before;
    assert!(
        reopened <= 2 * DEPTH as u64,
        "{reopened} reopens to climb {DEPTH} levels"
    );
    let (left, _) = stack[0].entries();
    assert!(left.is_empty());

    // a closed handle whose directory was replaced is not the same directory: ENOENT
    let root = &stack[0];
    root.create_dir_at(OsStr::new("a"), 0o755).unwrap();
    let a = root.open_dir_at(OsStr::new("a")).unwrap();
    let mut others = Vec::new();
    for i in 0..dirfd::limit() + 4 {
        let n = format!("o{i}");
        root.create_dir_at(OsStr::new(&n), 0o755).unwrap();
        others.push(root.open_dir_at(OsStr::new(&n)).unwrap()); // pushes `a` out
    }
    std::fs::rename(t.path().join("a"), t.path().join("a.old")).unwrap();
    std::fs::create_dir(t.path().join("a")).unwrap();
    let e = a
        .entries()
        .1
        .expect("a replaced directory must not be listed");
    assert_eq!(e.raw_os_error(), Some(libc::ENOENT));
    assert_eq!(a.metadata().unwrap_err().raw_os_error(), Some(libc::ENOENT));
    // …while one that was only closed, not replaced, opens again
    assert!(others[0].entries().1.is_none());

    drop(others);
    drop(a);

    // a chain of 40 Ki handles is released without recursion: each node holds its
    // parent, and dropping them one inside the other overflowed the stack (rm's test of
    // 32 Ki levels did, on the 2 MiB stack of a test thread)
    let mut h = root.open_dir_at(OsStr::new("a.old")).unwrap();
    for level in 0..40 * 1024 {
        h.create_dir_at(d, 0o755).unwrap();
        h = h
            .open_dir_at(d)
            .unwrap_or_else(|e| panic!("deep open at {level}: {e}"));
    }
    drop(h);
    assert!(dirfd::open_count() <= dirfd::limit() + 1);

    // Take the 40 Ki chain apart one level at a time, every path two components long:
    // `TempDir`'s `remove_dir_all` holds a descriptor per level, so under this soft limit
    // it failed with EMFILE and, being a `Drop`, said nothing — the tree stayed in /tmp
    // after every run. `close()` makes a removal that still fails fail the test.
    drop(stack);
    let top = t.path();
    let mut cur = top.join("a.old");
    let mut n = 0u32;
    while cur.join("d").exists() {
        let next = top.join(format!("x{}", n % 2));
        std::fs::rename(cur.join("d"), &next).unwrap();
        std::fs::remove_dir(&cur).unwrap();
        // the next level up is the one just moved; alternate names so it never collides
        cur = next;
        n += 1;
    }
    std::fs::remove_dir(&cur).unwrap();
    t.close().unwrap();
}
