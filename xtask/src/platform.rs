//! Host-specific helpers for xtask itself (xtask only runs on Linux/Unix hosts).

#[cfg(unix)]
use anyhow::Context as _;
use anyhow::Result;
use std::path::Path;

#[cfg(unix)]
pub fn make_tree_specials(dir: &Path) -> Result<()> {
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::{PermissionsExt, symlink};
    symlink("a.txt", dir.join("link-to-a"))?;
    symlink("missing", dir.join("dangling-link"))?;
    let bad = std::ffi::OsStr::from_bytes(b"bad-\xff-utf8");
    std::fs::write(dir.join(bad), "x\n")?;
    let st = std::process::Command::new("mkfifo")
        .arg(dir.join("fifo"))
        .status()?;
    anyhow::ensure!(st.success(), "mkfifo failed");
    std::fs::write(dir.join("unreadable"), "secret\n")?;
    std::fs::set_permissions(
        dir.join("unreadable"),
        std::fs::Permissions::from_mode(0o000),
    )?;
    Ok(())
}

#[cfg(not(unix))]
pub fn make_tree_specials(_dir: &Path) -> Result<()> {
    Ok(())
}

/// Copies the tree `src` to `dst` (gnu-diff directory inputs): directories, files,
/// symlinks and FIFOs, with their modes and modification times; a file that cannot be read
/// (`tree`'s `unreadable`) is recreated empty with its mode.
#[cfg(unix)]
pub fn copy_tree(src: &Path, dst: &Path) -> Result<()> {
    use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt, symlink};
    let md = std::fs::symlink_metadata(src)?;
    let ft = md.file_type();
    if ft.is_symlink() {
        symlink(std::fs::read_link(src)?, dst)?;
        return Ok(());
    }
    if ft.is_dir() {
        std::fs::create_dir(dst)?;
        let mut names: Vec<_> = std::fs::read_dir(src)?
            .map(|e| e.map(|e| e.file_name()))
            .collect::<std::io::Result<_>>()?;
        names.sort();
        for n in names {
            copy_tree(&src.join(&n), &dst.join(&n))?;
        }
    } else if ft.is_fifo() {
        // opening a FIFO would block: its time is left as created
        let st = std::process::Command::new("mkfifo").arg(dst).status()?;
        anyhow::ensure!(st.success(), "mkfifo failed");
        std::fs::set_permissions(dst, std::fs::Permissions::from_mode(md.mode() & 0o7777))?;
        return Ok(());
    } else {
        match std::fs::read(src) {
            Ok(b) => std::fs::write(dst, b)?,
            Err(_) => std::fs::write(dst, b"")?,
        }
    }
    std::fs::set_permissions(dst, std::fs::Permissions::from_mode(md.mode() & 0o7777))?;
    let t = std::time::UNIX_EPOCH
        + std::time::Duration::new(md.mtime().max(0) as u64, md.mtime_nsec() as u32);
    if let Ok(f) = std::fs::File::open(dst) {
        let _ = f.set_modified(t);
    } else {
        // mode 000: open fails; set the time through a temporary owner-read bit
        std::fs::set_permissions(dst, std::fs::Permissions::from_mode(0o400))?;
        if let Ok(f) = std::fs::File::open(dst) {
            let _ = f.set_modified(t);
        }
        std::fs::set_permissions(dst, std::fs::Permissions::from_mode(md.mode() & 0o7777))?;
    }
    Ok(())
}

#[cfg(not(unix))]
pub fn copy_tree(_src: &Path, _dst: &Path) -> Result<()> {
    anyhow::bail!("directory inputs need a Unix host")
}

#[cfg(unix)]
pub fn set_mode(p: &Path, mode: u32) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode))?;
    Ok(())
}

#[cfg(not(unix))]
pub fn set_mode(_p: &Path, _mode: u32) -> Result<()> {
    Ok(())
}

/// Gives the owner `rwx` on every directory under `root` (not following symlinks), so a
/// case's `mode: 0o000` directory does not stop `remove_dir_all`. Best effort.
#[cfg(unix)]
pub fn make_removable(root: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let Ok(md) = std::fs::symlink_metadata(root) else {
        return;
    };
    if !md.is_dir() {
        return;
    }
    let mode = md.permissions().mode();
    if mode & 0o700 != 0o700 {
        let _ = std::fs::set_permissions(root, std::fs::Permissions::from_mode(mode | 0o700));
    }
    if let Ok(rd) = std::fs::read_dir(root) {
        for e in rd.flatten() {
            make_removable(&e.path());
        }
    }
}

#[cfg(not(unix))]
pub fn make_removable(_root: &Path) {}

/// Sets the access and modification times of `p` (not following a symlink) to `secs`.
#[cfg(unix)]
pub fn set_mtime(p: &Path, secs: i64) -> Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(p.as_os_str().as_bytes())?;
    let t = libc::timespec {
        tv_sec: secs as libc::time_t,
        tv_nsec: 0,
    };
    let times = [t, t];
    // SAFETY: `c` is a NUL-terminated path and `times` two valid timespecs.
    let r = unsafe {
        libc::utimensat(
            libc::AT_FDCWD,
            c.as_ptr(),
            times.as_ptr(),
            libc::AT_SYMLINK_NOFOLLOW,
        )
    };
    if r != 0 {
        return Err(std::io::Error::last_os_error())
            .with_context(|| format!("utimensat {}", p.display()));
    }
    Ok(())
}

#[cfg(not(unix))]
pub fn set_mtime(_p: &Path, _secs: i64) -> Result<()> {
    Ok(())
}

#[cfg(unix)]
pub fn symlink(target: &str, link: &Path) -> Result<()> {
    std::os::unix::fs::symlink(target, link)?;
    Ok(())
}

#[cfg(not(unix))]
pub fn symlink(_target: &str, _link: &Path) -> Result<()> {
    anyhow::bail!("symlinks in golden fixtures need a Unix host")
}

/// `uid:gid` of the current user, for `docker run --user`.
pub fn uid_gid() -> String {
    let id = |flag: &str| {
        std::process::Command::new("id")
            .arg(flag)
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_else(|| "0".into())
    };
    format!("{}:{}", id("-u"), id("-g"))
}
