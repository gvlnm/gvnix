//! `At::create_dir_exact` under a umask (GNU's `install` has none). In a program of its own:
//! the umask is the whole process's.
#![cfg(target_os = "linux")]

use gvnix_applet_api::RunCtx;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;

/// `setfacl -d -m u::rwx,g::---,o::---`: version 2, then (tag, permissions, id) each.
fn default_acl(dir: &Path) {
    let mut v = 2u32.to_le_bytes().to_vec();
    for (tag, perm) in [(1u16, 7u16), (4, 0), (0x20, 0)] {
        v.extend(tag.to_le_bytes());
        v.extend(perm.to_le_bytes());
        v.extend(u32::MAX.to_le_bytes());
    }
    let p = std::ffi::CString::new(dir.as_os_str().as_bytes()).unwrap();
    let n = c"system.posix_acl_default";
    // SAFETY: both strings are NUL-terminated and `v` is readable for its length.
    let r = unsafe { libc::setxattr(p.as_ptr(), n.as_ptr(), v.as_ptr().cast(), v.len(), 0) };
    let e = std::io::Error::last_os_error();
    assert_eq!(r, 0, "this file system has no ACLs: {e}");
}

#[test]
fn the_mode_is_exact_but_for_what_the_parent_passes_on() {
    let t = tempfile::Builder::new()
        .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
        .unwrap();
    let ctx = RunCtx::new(
        t.path().to_path_buf(),
        Default::default(),
        0,
        Default::default(),
    );
    for d in ["plain", "acl", "sgid"] {
        fs::create_dir(t.path().join(d)).unwrap();
    }
    fs::set_permissions(t.path().join("sgid"), fs::Permissions::from_mode(0o2775)).unwrap();
    default_acl(&t.path().join("acl"));
    let fs_ = ctx.fs();
    for umask in [0o022, 0o077, 0o777] {
        // SAFETY: umask cannot fail; this process is this one test.
        unsafe { libc::umask(umask) };
        for (parent, mode) in [("plain", 0o755), ("acl", 0o700), ("sgid", 0o2755)] {
            let d = Path::new(parent).join("new");
            fs_.at(None, &d).create_dir_exact(0o755, None).unwrap();
            let got = fs::metadata(t.path().join(&d)).unwrap().mode() & 0o7777;
            assert_eq!(got, mode, "{parent} {umask:o}: {got:o}");
            fs::remove_dir(t.path().join(&d)).unwrap();
        }
    }
}
