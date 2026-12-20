//! `limit_file_size` (api-0.96): a write past the cap fails with EFBIG and the process lives.
//! An rlimit cannot be undone, so the check runs in a child: this test binary again, with
//! `GVNIX_SYS_FSIZE_CHILD` set.
#![cfg(unix)]

use std::io::Write;

#[test]
fn a_write_past_the_cap_is_efbig_not_a_signal() {
    if let Some(dir) = std::env::var_os("GVNIX_SYS_FSIZE_CHILD") {
        gvnix_sys::limit_file_size(4096).expect("setrlimit");
        let p = std::path::Path::new(&dir).join("big");
        let mut f = std::fs::File::create(&p).expect("create");
        f.write_all(&[b'x'; 4096]).expect("up to the cap");
        let e = f.write_all(b"y").expect_err("one byte past the cap");
        assert_eq!(e.raw_os_error(), Some(libc::EFBIG), "{e}");
        assert_eq!(std::fs::metadata(&p).expect("stat").len(), 4096);
        return;
    }
    let dir = std::env::temp_dir().join(format!("gvnix-sys-fsize-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let out = std::process::Command::new(std::env::current_exe().expect("exe"))
        .args([
            "--exact",
            "a_write_past_the_cap_is_efbig_not_a_signal",
            "--nocapture",
        ])
        .env("GVNIX_SYS_FSIZE_CHILD", &dir)
        .output()
        .expect("run the child");
    let _ = std::fs::remove_file(dir.join("big"));
    let _ = std::fs::remove_dir(&dir);
    assert!(
        out.status.success(),
        "child: {:?}\n{}{}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
