//! Every platform without a real implementation yet (Windows in the pilot): compiles,
//! answers what std can answer portably, and returns `Unsupported` for the rest.

use crate::{CanonLinks, CanonMode, FileKind, FileMeta, FsStats, LinkKind, Stream, Sys};
use std::fs::{File, Metadata};
use std::io;
use std::path::Path;
use std::path::{Component, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::SystemTime;

pub struct PlatformSys;

fn unsupported(what: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        format!("{what} is not supported on {}", crate::OS),
    )
}

fn ns(t: io::Result<SystemTime>) -> Option<i64> {
    match t.ok()?.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_nanos()).ok(),
        // before 1970
        Err(e) => i64::try_from(e.duration().as_nanos()).ok().map(|n| -n),
    }
}

pub(crate) fn meta(m: &Metadata) -> FileMeta {
    let t = m.file_type();
    let kind = if t.is_symlink() {
        FileKind::Symlink
    } else if t.is_dir() {
        FileKind::Dir
    } else if t.is_file() {
        FileKind::File
    } else {
        FileKind::Other
    };
    FileMeta {
        kind,
        size: m.len(),
        mode: None,
        uid: None,
        gid: None,
        nlink: None,
        inode: None,
        dev: None,
        atime: ns(m.accessed()),
        mtime: ns(m.modified()),
        ctime: None,
        btime: ns(m.created()),
        blocks: None,
        rdev: None,
        blksize: None,
    }
}

fn stat(p: &Path, follow: bool) -> io::Result<FileMeta> {
    #[cfg(windows)]
    return crate::windows::stat(p, follow);
    #[cfg(not(windows))]
    Ok(meta(&if follow {
        std::fs::metadata(p)?
    } else {
        std::fs::symlink_metadata(p)?
    }))
}

impl Sys for PlatformSys {
    fn metadata(&self, p: &Path, follow: bool) -> io::Result<FileMeta> {
        stat(p, follow)
    }

    fn file_metadata(&self, f: &File) -> io::Result<FileMeta> {
        #[cfg(windows)]
        return crate::windows::meta_of(f, None);
        #[cfg(not(windows))]
        Ok(meta(&f.metadata()?))
    }

    #[cfg(windows)]
    fn uname(&self) -> io::Result<crate::UtsName> {
        crate::windows::uname()
    }

    #[cfg(windows)]
    fn process_ids(&self) -> io::Result<crate::ProcessIds> {
        crate::windows::process_ids()
    }

    #[cfg(windows)]
    fn passwd_by_uid(&self, uid: u32) -> Option<crate::Passwd> {
        crate::windows::passwd_by_uid(uid)
    }

    /// The entry must exist, and Write fails on a read-only one; access lists are not asked.
    fn access(&self, p: &Path, a: crate::Access) -> io::Result<()> {
        access(p, a, true)
    }

    fn user_name(&self, _uid: u32) -> Option<String> {
        #[cfg(windows)]
        return crate::windows::user_name(_uid);
        #[cfg(not(windows))]
        None
    }

    #[cfg(windows)]
    fn mounts(&self) -> io::Result<Vec<crate::MountEntry>> {
        crate::disks_win::mounts()
    }

    fn group_name(&self, _gid: u32) -> Option<String> {
        None
    }

    fn is_terminal(&self, s: Stream) -> bool {
        use std::io::IsTerminal;
        match s {
            Stream::Stdin => io::stdin().is_terminal(),
            Stream::Stdout => io::stdout().is_terminal(),
            Stream::Stderr => io::stderr().is_terminal(),
        }
    }

    fn stream_identity(&self, _s: Stream) -> Option<(u64, u64)> {
        None
    }

    fn stream_is_append(&self, _s: Stream) -> bool {
        false
    }

    fn now_ns(&self) -> i64 {
        ns(Ok(SystemTime::now())).unwrap_or(0)
    }

    fn umask(&self) -> u32 {
        0o022
    }
}

fn access(p: &Path, a: crate::Access, follow: bool) -> io::Result<()> {
    let m = if follow {
        std::fs::metadata(p)?
    } else {
        std::fs::symlink_metadata(p)?
    };
    // the flag on a directory does not protect what is in it
    if matches!(a, crate::Access::Write) && !m.is_dir() && m.permissions().readonly() {
        return Err(io::Error::from(io::ErrorKind::PermissionDenied));
    }
    Ok(())
}

pub fn errno_name(_n: i32) -> Option<&'static str> {
    None
}

pub fn on_interrupt(_flag: Arc<AtomicBool>) -> io::Result<()> {
    Ok(()) // Ctrl-C terminates the process (the OS default).
}

pub fn on_stop_signals(_flag: Arc<AtomicBool>) -> io::Result<()> {
    Ok(()) // Ctrl-C terminates the process (the OS default).
}

pub fn on_end_signals(_flag: Arc<AtomicBool>) -> io::Result<()> {
    Ok(()) // Ctrl-C terminates the process (the OS default).
}

pub fn stop_signal() -> Option<i32> {
    None
}

#[cfg_attr(not(windows), allow(unused_variables))]
pub fn symlink(target: &Path, link: &Path, kind: LinkKind) -> io::Result<()> {
    #[cfg(windows)]
    return crate::windows::symlink(target, link, kind);
    #[cfg(not(windows))]
    Err(unsupported("symlink"))
}

#[cfg_attr(not(windows), allow(unused_variables))]
pub fn set_mode(p: &Path, mode: u32, follow: bool) -> io::Result<()> {
    #[cfg(windows)]
    return crate::windows::set_mode(p, mode, follow);
    #[cfg(not(windows))]
    Err(unsupported("chmod"))
}

pub fn set_owner(_p: &Path, _u: Option<u32>, _g: Option<u32>, _follow: bool) -> io::Result<()> {
    Err(unsupported("chown"))
}

#[cfg_attr(not(windows), allow(unused_variables))]
pub fn set_times(p: &Path, a: crate::SetTime, m: crate::SetTime, follow: bool) -> io::Result<()> {
    #[cfg(windows)]
    return crate::windows::set_times(p, a, m, follow);
    #[cfg(not(windows))]
    Err(unsupported("setting file times"))
}

pub fn terminal_size(_s: crate::Stream) -> Option<(u16, u16)> {
    None
}

pub fn open_tmpfile(_dir: &Path, _mode: u32) -> io::Result<Option<(File, File)>> {
    Ok(None)
}

pub fn open_read_nofollow(p: &Path) -> io::Result<File> {
    if std::fs::symlink_metadata(p)?.file_type().is_symlink() {
        return Err(unsupported("opening a symbolic link without following it"));
    }
    File::open(p)
}

pub fn open_read_ready(p: &Path, follow: bool) -> io::Result<File> {
    if follow {
        File::open(p)
    } else {
        open_read_nofollow(p)
    }
}

pub fn wait_readable(_f: &File, _ms: i32) -> bool {
    true
}

pub fn mknod(_p: &Path, _kind: crate::FileKind, _mode: u32, _rdev: u64) -> io::Result<()> {
    Err(unsupported("mknod"))
}

pub fn xattrs(_p: &Path, _follow: bool) -> io::Result<Vec<(Vec<u8>, Vec<u8>)>> {
    Err(unsupported("extended attributes"))
}

pub fn set_xattr(_p: &Path, _name: &[u8], _value: &[u8], _follow: bool) -> io::Result<()> {
    Err(unsupported("extended attributes"))
}

pub fn close_file(f: File) -> io::Result<()> {
    drop(f);
    Ok(())
}

#[cfg_attr(not(windows), allow(unused_variables))]
pub fn set_file_mode(f: &File, mode: u32) -> io::Result<()> {
    #[cfg(windows)]
    return crate::windows::set_file_mode(f, mode);
    #[cfg(not(windows))]
    Err(unsupported("chmod"))
}

pub fn file_xattrs(_f: &File) -> io::Result<Vec<(Vec<u8>, Vec<u8>)>> {
    Err(unsupported("extended attributes"))
}

pub fn set_file_xattr(_f: &File, _name: &[u8], _value: &[u8]) -> io::Result<()> {
    Err(unsupported("extended attributes"))
}

pub fn set_file_owner(_f: &File, _u: Option<u32>, _g: Option<u32>) -> io::Result<()> {
    Err(unsupported("chown"))
}

#[cfg_attr(not(windows), allow(unused_variables))]
pub fn set_file_times(f: &File, a: crate::SetTime, m: crate::SetTime) -> io::Result<()> {
    #[cfg(windows)]
    return crate::windows::set_file_times(f, a, m);
    #[cfg(not(windows))]
    Err(unsupported("setting file times"))
}

pub fn sized_file(f: &File) -> Option<(u64, u64)> {
    let m = f.metadata().ok()?;
    m.file_type().is_file().then_some((m.len(), 512))
}

pub fn page_size() -> u64 {
    4096
}

/// No OS CSPRNG call without a platform crate here. The standard library's hash keys
/// are drawn from the OS generator (`ProcessPrng` on Windows), and each `RandomState`
/// is a fresh key, so SipHash over a counter, under keys the caller cannot see, is the
/// unpredictable source we can offer.
pub fn secure_random(buf: &mut [u8]) -> io::Result<()> {
    use std::hash::{BuildHasher, RandomState};
    for (i, chunk) in buf.chunks_mut(8).enumerate() {
        let v = RandomState::new().hash_one(i as u64).to_le_bytes();
        chunk.copy_from_slice(&v[..chunk.len()]);
    }
    Ok(())
}

pub fn statfs(_p: &Path) -> io::Result<FsStats> {
    #[cfg(windows)]
    return crate::disks_win::statfs(_p);
    #[cfg(not(windows))]
    Err(unsupported("statfs"))
}

/// On Windows, whose volumes have one number: that is the minor one.
pub fn dev_major(dev: u64) -> Option<u64> {
    cfg!(windows).then_some(dev >> 32)
}

pub fn dev_minor(dev: u64) -> Option<u64> {
    cfg!(windows).then_some(dev & 0xFFFF_FFFF)
}

pub fn makedev(major: u64, minor: u64) -> Option<u64> {
    let fits = major >> 32 == 0 && minor >> 32 == 0;
    (cfg!(windows) && fits).then_some(major << 32 | minor)
}

pub fn sync_all_filesystems() {}

pub fn open_for_sync(p: &Path) -> io::Result<File> {
    std::fs::OpenOptions::new().read(true).open(p)
}

pub fn sync_file_system(f: &File) -> io::Result<()> {
    f.sync_all()
}

pub fn create_dir_mode(p: &Path, _mode: Option<u32>) -> io::Result<()> {
    std::fs::create_dir(p)
}

pub fn open_write(p: &Path, o: &std::fs::OpenOptions, _mode: Option<u32>) -> io::Result<File> {
    o.open(p)
}

pub fn inherit_stream(_s: Stream) -> io::Result<std::process::Stdio> {
    Ok(std::process::Stdio::inherit())
}

pub fn create_private(p: &std::path::Path, contents: &[u8]) -> io::Result<()> {
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(p)?;
    make_private(p)?;
    f.write_all(contents)
}

pub fn make_private(_p: &Path) -> io::Result<()> {
    #[cfg(windows)]
    return crate::windows::make_private(_p);
    #[cfg(not(windows))]
    Err(unsupported("a private file"))
}

pub fn memory_file(_: &[u8]) -> io::Result<File> {
    Err(io::ErrorKind::Unsupported.into())
}

pub fn pass_to_child(_: &mut std::process::Command, _: &File) -> io::Result<String> {
    Err(io::ErrorKind::Unsupported.into())
}

pub fn ask_unseen(_: &str) -> io::Result<Option<String>> {
    Ok(None)
}

pub fn create_private_dir(p: &Path) -> io::Result<()> {
    #[cfg(windows)]
    return crate::windows::create_private_dir(p);
    #[cfg(not(windows))]
    std::fs::create_dir(p)
}

pub fn zone_rule() -> Option<String> {
    #[cfg(windows)]
    return crate::windows::zone_rule();
    #[cfg(not(windows))]
    None
}

pub fn signed_in_users() -> Option<u64> {
    #[cfg(windows)]
    return crate::windows::signed_in().ok();
    #[cfg(not(windows))]
    None
}

pub fn euid() -> Option<u32> {
    None
}

pub fn inherited_fd(_n: i32) -> io::Result<File> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "fd: ports are not available on this platform",
    ))
}

pub fn stream_file(_s: Stream) -> Option<File> {
    None
}

pub fn signal_of(_st: &std::process::ExitStatus) -> Option<u8> {
    None
}

pub fn interrupt(child: &mut std::process::Child) -> io::Result<()> {
    child.kill()
}

pub fn is_append(_f: &File) -> bool {
    false
}

pub fn read_dir_raw(
    p: &Path,
) -> io::Result<Box<dyn Iterator<Item = io::Result<crate::RawDirEntry>>>> {
    // no raw readdir here: the dots first, then std's order
    let dots = [".", ".."].map(|n| {
        Ok(crate::RawDirEntry {
            name: n.into(),
            kind: Some(FileKind::Dir),
            inode: None,
        })
    });
    let rest = std::fs::read_dir(p)?.map(|e| {
        let e = e?;
        let kind = e.file_type().ok().map(|t| {
            if t.is_symlink() {
                FileKind::Symlink
            } else if t.is_dir() {
                FileKind::Dir
            } else if t.is_file() {
                FileKind::File
            } else {
                FileKind::Other
            }
        });
        Ok(crate::RawDirEntry {
            name: e.file_name(),
            kind,
            inode: None,
        })
    });
    Ok(Box::new(dots.into_iter().chain(rest)))
}

pub fn exit_signal(_st: &std::process::ExitStatus) -> Option<i32> {
    None
}

/// Off Unix the pilot keeps its first, simpler resolver: links followed only, and none of
/// GNU's trailing-`/` rules.
pub fn canonicalize(
    cwd: &Path,
    name: &Path,
    mode: CanonMode,
    links: CanonLinks,
) -> io::Result<PathBuf> {
    if links != CanonLinks::Follow {
        return Err(io::Error::from(io::ErrorKind::Unsupported));
    }
    if name.as_os_str().is_empty() {
        return Err(io::Error::from(io::ErrorKind::NotFound));
    }
    let abs = cwd.join(name);
    match mode {
        CanonMode::Existing => std::fs::canonicalize(abs),
        CanonMode::AllButLast | CanonMode::Missing => canon_lenient(&abs, mode),
    }
}

/// `readlink -f` / `realpath -m`: resolve symlinks of the existing prefix, then append the
/// rest lexically (`..` pops).
fn canon_lenient(abs: &Path, mode: CanonMode) -> io::Result<PathBuf> {
    let comps: Vec<Component<'_>> = abs.components().collect();
    let mut out = PathBuf::new();
    let mut i = 0;
    let mut hops = 0;
    let mut pending: Vec<std::ffi::OsString> = Vec::new();
    for c in &comps {
        match c {
            Component::Prefix(_) | Component::RootDir => out.push(c),
            Component::CurDir => {}
            other => pending.push(other.as_os_str().to_os_string()),
        }
    }
    while i < pending.len() {
        let name = pending[i].clone();
        i += 1;
        if name == ".." {
            out.pop();
            continue;
        }
        let cand = out.join(&name);
        match std::fs::symlink_metadata(&cand) {
            Ok(m) if m.file_type().is_symlink() => {
                hops += 1;
                if hops > 40 {
                    return Err(io::Error::other("Too many levels of symbolic links"));
                }
                let target = std::fs::read_link(&cand)?;
                let mut rest: Vec<std::ffi::OsString> = Vec::new();
                if target.is_absolute() {
                    out = PathBuf::new();
                }
                for tc in target.components() {
                    match tc {
                        Component::Prefix(_) | Component::RootDir => out.push(tc),
                        Component::CurDir => {}
                        other => rest.push(other.as_os_str().to_os_string()),
                    }
                }
                rest.extend(pending.drain(i..));
                pending.truncate(i);
                pending.extend(rest);
            }
            Ok(_) => out.push(&name),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let last = i >= pending.len();
                if mode == CanonMode::AllButLast && !last {
                    return Err(e);
                }
                out.push(&name);
            }
            Err(e) => return Err(e),
        }
    }
    Ok(out)
}

// ---- directory handles (api-0.53), by path ------------------------------------------------

/// The same interface as the Unix descriptor, by path: a portable fallback that is **not**
/// safe against a directory swapped for a link while a walk runs (documented in 04).
#[derive(Debug)]
pub struct DirFd(PathBuf);

fn one_name(name: &std::ffi::OsStr) -> io::Result<&std::ffi::OsStr> {
    let s = name.to_string_lossy(); // lint: allow(lossy) validation only
    if s.is_empty() || s == "." || s == ".." || s.contains('/') || s.contains('\\') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a single file name",
        ));
    }
    Ok(name)
}

/// No descriptors are held by a path handle, so nothing needs a budget.
pub fn open_files_limit() -> Option<u64> {
    None
}

/// No `EDQUOT` here: the same words as an `Other` error.
pub fn quota_exceeded() -> io::Error {
    io::Error::other("Disk quota exceeded")
}

/// See [`crate::physical_memory`].
pub fn physical_memory() -> Option<u64> {
    #[cfg(windows)]
    return crate::process::physical_memory();
    #[cfg(not(windows))]
    None
}

/// No affinity call here: `available_parallelism` for both counts.
pub fn cpu_counts() -> (usize, usize) {
    let n = std::thread::available_parallelism().map_or(1, |n| n.get());
    (n, n)
}

/// No rlimits: nothing to cap.
pub fn limit_file_size(_bytes: u64) -> io::Result<()> {
    Ok(())
}

pub fn open_dir(p: &Path, follow: bool) -> io::Result<DirFd> {
    let m = if follow {
        std::fs::metadata(p)?
    } else {
        std::fs::symlink_metadata(p)?
    };
    if !m.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotADirectory,
            "not a directory",
        ));
    }
    Ok(DirFd(p.to_path_buf()))
}

pub fn enter_dir(p: &Path, follow: bool) -> io::Result<DirFd> {
    open_dir(p, follow)
}

/// One entry held for changes: here its path, without a guarantee.
#[derive(Debug)]
pub struct Pin(PathBuf);

pub fn pin(p: &Path, follow: bool) -> io::Result<Pin> {
    if follow {
        return Ok(Pin(std::fs::canonicalize(p)?));
    }
    std::fs::symlink_metadata(p)?;
    Ok(Pin(p.to_path_buf()))
}

pub fn file_clock() -> Option<i64> {
    None
}

impl Pin {
    pub fn stat(&self) -> io::Result<FileMeta> {
        stat(&self.0, false)
    }

    pub fn set_owner(&self, uid: Option<u32>, gid: Option<u32>) -> io::Result<()> {
        set_owner(&self.0, uid, gid, false)
    }

    pub fn set_times(&self, atime: crate::SetTime, mtime: crate::SetTime) -> io::Result<()> {
        set_times(&self.0, atime, mtime, false)
    }

    pub fn set_mode(&self, mode: u32) -> io::Result<()> {
        set_mode(&self.0, mode, false)
    }

    pub fn link(&self, dir: Option<&DirFd>, to: &Path) -> io::Result<()> {
        link(None, &self.0, dir, to, false)
    }

    pub fn set_xattr(&self, _name: &[u8], _value: &[u8]) -> io::Result<()> {
        Err(unsupported("extended attributes"))
    }

    pub fn is_local(&self) -> bool {
        false
    }

    pub fn has_default_acl(&self) -> bool {
        false
    }
}

pub fn rename_into(from: &Path, dir: &DirFd, to: &std::ffi::OsStr) -> io::Result<()> {
    crate::rename(from, &dir.0.join(one_name(to)?))
}

pub fn link(
    dir: Option<&DirFd>,
    from: &Path,
    to_dir: Option<&DirFd>,
    to: &Path,
    follow: bool,
) -> io::Result<()> {
    let at = |d: Option<&DirFd>, p: &Path| match d {
        Some(d) => Ok(d.0.join(one_name(p.as_os_str())?)),
        None => Ok::<_, io::Error>(p.to_path_buf()),
    };
    let from = at(dir, from)?;
    let from = if follow {
        std::fs::canonicalize(from)?
    } else {
        from
    };
    std::fs::hard_link(from, at(to_dir, to)?)
}

impl DirFd {
    pub fn pin(&self) -> io::Result<Pin> {
        pin(&self.0, false)
    }

    pub fn is_local(&self) -> bool {
        false
    }

    pub fn pin_at(&self, name: &std::ffi::OsStr, follow: bool) -> io::Result<Pin> {
        pin(&self.0.join(one_name(name)?), follow)
    }

    pub fn set_owner(&self, uid: Option<u32>, gid: Option<u32>) -> io::Result<()> {
        set_owner(&self.0, uid, gid, true)
    }

    pub fn set_mode(&self, mode: u32) -> io::Result<()> {
        set_mode(&self.0, mode, true)
    }

    pub fn set_times(&self, atime: crate::SetTime, mtime: crate::SetTime) -> io::Result<()> {
        set_times(&self.0, atime, mtime, true)
    }

    pub fn enter_dir_at(&self, name: &std::ffi::OsStr, follow: bool) -> io::Result<DirFd> {
        open_dir(&self.0.join(one_name(name)?), follow)
    }

    pub fn stat(&self) -> io::Result<FileMeta> {
        stat(&self.0, true)
    }

    pub fn stat_at(&self, name: &std::ffi::OsStr, follow: bool) -> io::Result<FileMeta> {
        stat(&self.0.join(one_name(name)?), follow)
    }

    pub fn open_dir_at(&self, name: &std::ffi::OsStr) -> io::Result<DirFd> {
        open_dir(&self.0.join(one_name(name)?), false)
    }

    pub fn set_child_cwd(&self, c: &mut std::process::Command) -> io::Result<()> {
        c.current_dir(&self.0);
        Ok(())
    }

    pub fn read_link_at(&self, name: &std::ffi::OsStr) -> io::Result<std::ffi::OsString> {
        Ok(std::fs::read_link(self.0.join(one_name(name)?))?.into_os_string())
    }

    pub fn open_parent(&self) -> io::Result<DirFd> {
        match self.0.parent() {
            Some(p) => open_dir(p, true),
            None => open_dir(&self.0, true),
        }
    }

    pub fn enter_parent(&self) -> io::Result<DirFd> {
        self.open_parent()
    }

    pub fn open_dir_at_following(&self, name: &std::ffi::OsStr) -> io::Result<DirFd> {
        open_dir(&self.0.join(one_name(name)?), true)
    }

    pub fn set_owner_at(
        &self,
        name: &std::ffi::OsStr,
        uid: Option<u32>,
        gid: Option<u32>,
        follow: bool,
    ) -> io::Result<()> {
        set_owner(&self.0.join(one_name(name)?), uid, gid, follow)
    }

    pub fn mkdir_at(&self, name: &std::ffi::OsStr, mode: u32) -> io::Result<()> {
        let _ = mode;
        std::fs::create_dir(self.0.join(one_name(name)?))
    }

    /// Without `faccessat`: the entry must exist, and Write fails on a read-only one.
    pub fn access_at(&self, name: &std::ffi::OsStr, a: crate::Access) -> io::Result<()> {
        access(&self.0.join(one_name(name)?), a, false)
    }

    pub fn unlink_at(&self, name: &std::ffi::OsStr, dir: bool) -> io::Result<()> {
        let p = self.0.join(one_name(name)?);
        if dir {
            std::fs::remove_dir(p)
        } else {
            std::fs::remove_file(p)
        }
    }

    pub fn xattrs(&self) -> io::Result<Vec<(Vec<u8>, Vec<u8>)>> {
        Err(unsupported("extended attributes"))
    }

    pub fn set_xattr(&self, _name: &[u8], _value: &[u8]) -> io::Result<()> {
        Err(unsupported("extended attributes"))
    }

    pub fn try_clone(&self) -> io::Result<DirFd> {
        Ok(DirFd(self.0.clone()))
    }

    /// Refuses a link when it must not be followed; a check and then the call, no more.
    fn entry(&self, name: &std::ffi::OsStr, follow: bool) -> io::Result<PathBuf> {
        let p = self.0.join(one_name(name)?);
        if !follow && std::fs::symlink_metadata(&p).is_ok_and(|m| m.is_symlink()) {
            return Err(io::Error::other("is a symbolic link"));
        }
        Ok(p)
    }

    pub fn open_read_at(&self, name: &std::ffi::OsStr, follow: bool) -> io::Result<std::fs::File> {
        std::fs::File::open(self.entry(name, follow)?)
    }

    pub fn open_read_ready_at(
        &self,
        name: &std::ffi::OsStr,
        follow: bool,
    ) -> io::Result<std::fs::File> {
        self.open_read_at(name, follow)
    }

    pub fn open_write_at(
        &self,
        name: &std::ffi::OsStr,
        o: crate::OpenAt,
        follow: bool,
    ) -> io::Result<std::fs::File> {
        std::fs::OpenOptions::new()
            .write(true)
            .append(o.append)
            .truncate(o.truncate && !o.append)
            .create(o.create)
            .create_new(o.exclusive)
            .open(self.entry(name, follow || o.exclusive)?)
    }

    pub fn rename_to(
        &self,
        from: &std::ffi::OsStr,
        dir: &DirFd,
        to: &std::ffi::OsStr,
    ) -> io::Result<()> {
        crate::rename(&self.0.join(one_name(from)?), &dir.0.join(one_name(to)?))
    }

    pub fn link_to(
        &self,
        from: &std::ffi::OsStr,
        dir: &DirFd,
        to: &std::ffi::OsStr,
    ) -> io::Result<()> {
        std::fs::hard_link(self.0.join(one_name(from)?), dir.0.join(one_name(to)?))
    }

    pub fn symlink_at(
        &self,
        target: &Path,
        name: &std::ffi::OsStr,
        kind: LinkKind,
    ) -> io::Result<()> {
        symlink(target, &self.0.join(one_name(name)?), kind)
    }

    pub fn mknod_at(
        &self,
        name: &std::ffi::OsStr,
        kind: FileKind,
        mode: u32,
        rdev: u64,
    ) -> io::Result<()> {
        mknod(&self.0.join(one_name(name)?), kind, mode, rdev)
    }

    pub fn set_times_at(
        &self,
        name: &std::ffi::OsStr,
        atime: crate::SetTime,
        mtime: crate::SetTime,
        follow: bool,
    ) -> io::Result<()> {
        set_times(&self.0.join(one_name(name)?), atime, mtime, follow)
    }

    pub fn set_mode_at(&self, name: &std::ffi::OsStr, mode: u32) -> io::Result<()> {
        set_mode(&self.0.join(one_name(name)?), mode, false)
    }

    pub fn entries_with_dots(&self) -> (Vec<crate::RawDirEntry>, Option<io::Error>) {
        // the platform's listing has no `.` and `..`: they come first
        let mut v: Vec<crate::RawDirEntry> = [".", ".."]
            .iter()
            .map(|n| crate::RawDirEntry {
                name: std::ffi::OsString::from(n),
                kind: Some(FileKind::Dir),
                inode: None,
            })
            .collect();
        let (rest, e) = self.entries();
        v.extend(rest);
        (v, e)
    }

    pub fn entries(&self) -> (Vec<crate::RawDirEntry>, Option<io::Error>) {
        let mut v = Vec::new();
        let it = match std::fs::read_dir(&self.0) {
            Ok(it) => it,
            Err(e) => return (v, Some(e)),
        };
        for e in it {
            match e {
                Ok(e) => v.push(crate::RawDirEntry {
                    name: e.file_name(),
                    kind: e.file_type().ok().map(|t| {
                        if t.is_symlink() {
                            FileKind::Symlink
                        } else if t.is_dir() {
                            FileKind::Dir
                        } else if t.is_file() {
                            FileKind::File
                        } else {
                            FileKind::Other
                        }
                    }),
                    inode: None,
                }),
                Err(e) => return (v, Some(e)),
            }
        }
        (v, None)
    }
}

pub fn launch_guard() -> impl Drop {
    struct NoGuard;
    impl Drop for NoGuard {
        fn drop(&mut self) {}
    }
    NoGuard
}

pub fn forward_signals_to_children() -> io::Result<()> {
    Ok(())
}

pub fn set_thread_name(_name: &str) {}
