//! Handles while the descriptor budget (`dirfd::set_limit`) keeps only one open. In a program of
//! its own: the limit is the whole process's.
#![cfg(unix)]

use gvnix_applet_api::{RunCtx, dirfd};
use std::ffi::OsStr;
use std::fs;
use std::path::Path;

/// api-0.151: the calls that name two directories work while the budget has closed
/// both, and from two threads in opposite directions.
#[test]
fn renames_between_two_handles_do_not_wait_for_each_other() {
    use std::os::unix::fs::PermissionsExt;
    let t = tempfile::tempdir().unwrap();
    for d in ["a", "b"] {
        fs::create_dir(t.path().join(d)).unwrap();
        fs::write(t.path().join(d).join(d), d).unwrap();
        fs::create_dir(t.path().join(d).join("w")).unwrap();
    }
    let ctx = RunCtx::new(
        t.path().to_path_buf(),
        Default::default(),
        0,
        Default::default(),
    );
    let fs_ = ctx.fs();
    let a = fs_.open_dir(Path::new("a"), false).unwrap();
    let b = fs_.open_dir(Path::new("b"), false).unwrap();
    // One descriptor for all handles. The limit is applied when one is opened, so each round
    // opens a third directory: that closes one of the two or both.
    let was = dirfd::set_limit(1);
    let before = dirfd::reopen_count();
    std::thread::scope(|s| {
        for (x, y, n) in [(&a, &b, "a"), (&b, &a, "b")] {
            s.spawn(move || {
                let n = OsStr::new(n);
                for _ in 0..2000 {
                    x.enter_dir_at(OsStr::new("w"), false).unwrap();
                    x.rename_at(n, y, n).unwrap();
                    y.rename_at(n, x, n).unwrap();
                }
            });
        }
    });
    assert!(a.metadata_at(OsStr::new("a"), false).is_ok());
    assert!(b.metadata_at(OsStr::new("b"), false).is_ok());
    assert!(dirfd::reopen_count() > before + 100);
    // a directory that may be entered but not listed is found again as well
    let shut = fs::Permissions::from_mode(0o300);
    fs::set_permissions(t.path().join("a/w"), shut).unwrap();
    let w = a.enter_dir_at(OsStr::new("w"), false).unwrap();
    b.metadata().unwrap();
    a.metadata().unwrap();
    w.create_dir_at(OsStr::new("in"), 0o755).unwrap();
    dirfd::set_limit(was);
    let open = fs::Permissions::from_mode(0o700);
    fs::set_permissions(t.path().join("a/w"), open).unwrap();
    assert!(t.path().join("a/w/in").is_dir());
}
