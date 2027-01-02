//! Linux and macOS.

use crate::{
    Access, FileKind, FileMeta, FsStats, GroupEntry, LinkKind, MountEntry, Passwd, ProcessIds,
    Stream, Sys, UtsName,
};
use std::ffi::{CStr, CString};
use std::fs::{File, Metadata};
use std::io;
use std::os::fd::{AsRawFd as _, BorrowedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

pub struct PlatformSys;

fn ns(sec: i64, nsec: i64) -> i64 {
    sec.saturating_mul(1_000_000_000).saturating_add(nsec)
}

fn meta(m: &Metadata) -> FileMeta {
    let t = m.file_type();
    let kind = if t.is_symlink() {
        FileKind::Symlink
    } else if t.is_dir() {
        FileKind::Dir
    } else if t.is_file() {
        FileKind::File
    } else if t.is_fifo() {
        FileKind::Fifo
    } else if t.is_socket() {
        FileKind::Socket
    } else if t.is_block_device() {
        FileKind::Block
    } else if t.is_char_device() {
        FileKind::Char
    } else {
        FileKind::Other
    };
    let btime = m.created().ok().and_then(|t| {
        t.duration_since(std::time::UNIX_EPOCH)
            .ok()
            .and_then(|d| i64::try_from(d.as_nanos()).ok())
    });
    FileMeta {
        kind,
        size: m.size(),
        mode: Some(m.mode()),
        uid: Some(m.uid()),
        gid: Some(m.gid()),
        nlink: Some(m.nlink()),
        inode: Some(m.ino()),
        dev: Some(m.dev()),
        atime: Some(ns(m.atime(), m.atime_nsec())),
        mtime: Some(ns(m.mtime(), m.mtime_nsec())),
        ctime: Some(ns(m.ctime(), m.ctime_nsec())),
        btime,
        blocks: Some(m.blocks()),
        rdev: Some(m.rdev()),
        blksize: Some(m.blksize()),
    }
}

fn cpath(p: &Path) -> io::Result<CString> {
    CString::new(p.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains a NUL byte"))
}

fn check(r: libc::c_int) -> io::Result<()> {
    if r == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Whether the reader of write descriptor `fd` is gone: POLLERR (a pipe without reader)
/// and POLLHUP are reported whatever `events` asks for.
fn reader_gone(fd: RawFd) -> bool {
    let mut pfd = libc::pollfd {
        fd,
        events: 0,
        revents: 0,
    };
    // SAFETY: one valid pollfd; timeout 0 never blocks.
    let n = unsafe { libc::poll(&mut pfd, 1, 0) };
    n > 0 && pfd.revents & (libc::POLLERR | libc::POLLHUP) != 0
}

/// See [`crate::wait_readable`].
pub fn wait_readable(f: &File, ms: i32) -> bool {
    let mut pfd = libc::pollfd {
        fd: f.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: one valid pollfd, open as long as `f` is borrowed.
    let n = unsafe { libc::poll(&mut pfd, 1, ms) };
    // an error is for the read to report; a signal is no news yet
    n > 0 || n < 0 && io::Error::last_os_error().kind() != io::ErrorKind::Interrupted
}

fn fd_of(s: Stream) -> RawFd {
    match s {
        Stream::Stdin => 0,
        Stream::Stdout => 1,
        Stream::Stderr => 2,
    }
}

fn fstat_fd(fd: RawFd) -> Option<libc::stat> {
    let mut st = std::mem::MaybeUninit::<libc::stat>::uninit();
    // SAFETY: `st` is a valid out-pointer for one `struct stat`; fstat on a bad fd fails
    // with EBADF and leaves it untouched, and we only read it on success.
    let r = unsafe { libc::fstat(fd, st.as_mut_ptr()) };
    // SAFETY: fstat returned 0, so it initialized `st`.
    (r == 0).then(|| unsafe { st.assume_init() })
}

/// A static glibc binary must not load NSS modules: `getpwuid_r` would `dlopen` the
/// system's `libnss_*.so` of whatever glibc version is installed, which can crash or fail
/// when it is not the one gvnix was linked against. A static build reads the files
/// database itself, as musl and Go's pure lookup do; a user known only to LDAP or SSSD then
/// shows as a number, which is what GNU prints when a lookup fails.
const STATIC: bool = cfg!(target_feature = "crt-static");

static PASSWD: std::sync::OnceLock<std::collections::HashMap<u32, String>> =
    std::sync::OnceLock::new();
static GROUP: std::sync::OnceLock<std::collections::HashMap<u32, String>> =
    std::sync::OnceLock::new();

/// `name:x:id:…` lines → id → the first name with that id (the files backend's order).
fn parse_db(text: &[u8]) -> std::collections::HashMap<u32, String> {
    let mut m = std::collections::HashMap::new();
    for (id, name) in parse_db_all(text) {
        m.entry(id).or_insert(name);
    }
    m
}

fn files_name(
    cache: &'static std::sync::OnceLock<std::collections::HashMap<u32, String>>,
    path: &str,
    id: u32,
) -> Option<String> {
    cache
        .get_or_init(|| {
            std::fs::read(path)
                .map(|t| parse_db(&t))
                .unwrap_or_default()
        })
        .get(&id)
        .cloned()
}

type IdCache = std::sync::Mutex<std::collections::HashMap<u32, Option<String>>>;
static NSS_USERS: std::sync::OnceLock<IdCache> = std::sync::OnceLock::new();
static NSS_GROUPS: std::sync::OnceLock<IdCache> = std::sync::OnceLock::new();

/// Each id is looked up once per process, found or not, as GNU's `idcache` (getuser,
/// getgroup) does: without nscd, every `getpwuid_r` re-reads `/etc/passwd` (`ls -l` on
/// 1 807 entries made 3 614 opens of `/etc/passwd` and `/etc/group`).
fn nss_cached(
    cache: &'static std::sync::OnceLock<IdCache>,
    id: u32,
    look: fn(u32) -> Option<String>,
) -> Option<String> {
    let m = cache.get_or_init(Default::default);
    if let Some(hit) = m.lock().ok().and_then(|g| g.get(&id).cloned()) {
        return hit;
    }
    let name = look(id);
    if let Ok(mut g) = m.lock() {
        g.insert(id, name.clone());
    }
    name
}

fn nss_user(uid: u32) -> Option<String> {
    let mut buf = vec![0 as libc::c_char; 4096];
    let mut pw = std::mem::MaybeUninit::<libc::passwd>::uninit();
    let mut res: *mut libc::passwd = std::ptr::null_mut();
    // SAFETY: all pointers are valid for the given lengths; getpwuid_r writes only
    // into `pw`/`buf` and sets `res` to `pw` on success or null otherwise.
    let r =
        unsafe { libc::getpwuid_r(uid, pw.as_mut_ptr(), buf.as_mut_ptr(), buf.len(), &mut res) };
    if r != 0 || res.is_null() {
        return None;
    }
    // SAFETY: on success `pw_name` points to a NUL-terminated string inside `buf`.
    let name = unsafe { CStr::from_ptr((*res).pw_name) };
    Some(name.to_string_lossy().into_owned()) // lint: allow(lossy) user names are text
}

fn nss_group(gid: u32) -> Option<String> {
    let mut buf = vec![0 as libc::c_char; 4096];
    let mut gr = std::mem::MaybeUninit::<libc::group>::uninit();
    let mut res: *mut libc::group = std::ptr::null_mut();
    // SAFETY: as in `nss_user`, for getgrgid_r.
    let r =
        unsafe { libc::getgrgid_r(gid, gr.as_mut_ptr(), buf.as_mut_ptr(), buf.len(), &mut res) };
    if r != 0 || res.is_null() {
        return None;
    }
    // SAFETY: on success `gr_name` points to a NUL-terminated string inside `buf`.
    let name = unsafe { CStr::from_ptr((*res).gr_name) };
    Some(name.to_string_lossy().into_owned()) // lint: allow(lossy) group names are text
}

/// `name:x:id:…` lines → name → id (the first line with that name wins).
fn parse_db_names(text: &[u8]) -> std::collections::HashMap<String, u32> {
    let mut m = std::collections::HashMap::new();
    for (id, name) in parse_db_all(text) {
        m.entry(name).or_insert(id);
    }
    m
}

fn parse_db_all(text: &[u8]) -> Vec<(u32, String)> {
    let mut v = Vec::new();
    for line in text.split(|&b| b == b'\n') {
        if line
            .first()
            .is_none_or(|&b| b == b'#' || b == b'+' || b == b'-')
        {
            continue;
        }
        let mut f = line.split(|&b| b == b':');
        let (Some(name), Some(_), Some(id)) = (f.next(), f.next(), f.next()) else {
            continue;
        };
        let Some(id) = std::str::from_utf8(id)
            .ok()
            .and_then(|s| s.parse::<u32>().ok())
        else {
            continue;
        };
        if let Ok(name) = std::str::from_utf8(name)
            && !name.is_empty()
        {
            v.push((id, name.to_string()));
        }
    }
    v
}

static PASSWD_NAMES: std::sync::OnceLock<std::collections::HashMap<String, u32>> =
    std::sync::OnceLock::new();
static GROUP_NAMES: std::sync::OnceLock<std::collections::HashMap<String, u32>> =
    std::sync::OnceLock::new();

fn files_id(
    cache: &'static std::sync::OnceLock<std::collections::HashMap<String, u32>>,
    path: &str,
    name: &str,
) -> Option<u32> {
    cache
        .get_or_init(|| {
            std::fs::read(path)
                .map(|t| parse_db_names(&t))
                .unwrap_or_default()
        })
        .get(name)
        .copied()
}

fn nss_user_id(name: &str) -> Option<u32> {
    let c = CString::new(name).ok()?;
    let mut buf = vec![0 as libc::c_char; 4096];
    let mut pw = std::mem::MaybeUninit::<libc::passwd>::uninit();
    let mut res: *mut libc::passwd = std::ptr::null_mut();
    // SAFETY: all pointers are valid for the given lengths; getpwnam_r writes only into
    // `pw`/`buf` and sets `res` to `pw` on success or null otherwise.
    let r = unsafe {
        libc::getpwnam_r(
            c.as_ptr(),
            pw.as_mut_ptr(),
            buf.as_mut_ptr(),
            buf.len(),
            &mut res,
        )
    };
    if r != 0 || res.is_null() {
        return None;
    }
    // SAFETY: on success `res` points to the initialized `pw`.
    Some(unsafe { (*res).pw_uid })
}

fn nss_group_id(name: &str) -> Option<u32> {
    let c = CString::new(name).ok()?;
    let mut buf = vec![0 as libc::c_char; 4096];
    let mut gr = std::mem::MaybeUninit::<libc::group>::uninit();
    let mut res: *mut libc::group = std::ptr::null_mut();
    // SAFETY: as in `nss_user_id`, for getgrnam_r.
    let r = unsafe {
        libc::getgrnam_r(
            c.as_ptr(),
            gr.as_mut_ptr(),
            buf.as_mut_ptr(),
            buf.len(),
            &mut res,
        )
    };
    if r != 0 || res.is_null() {
        return None;
    }
    // SAFETY: on success `res` points to the initialized `gr`.
    Some(unsafe { (*res).gr_gid })
}

/// Calls a `get*_r` function with a growing buffer until it stops failing with `ERANGE`.
fn with_nss_buf<T>(
    mut f: impl FnMut(&mut [libc::c_char]) -> (libc::c_int, Option<T>),
) -> Option<T> {
    let mut len = 4096;
    loop {
        let mut buf = vec![0 as libc::c_char; len];
        match f(&mut buf) {
            (0, v) => return v,
            (libc::ERANGE, _) if len < 1 << 20 => len *= 4,
            _ => return None,
        }
    }
}

/// A NUL-terminated C string as Rust text (lossy: names are ASCII in practice).
///
/// # Safety
/// `p` is null or points to a NUL-terminated string.
unsafe fn c_text(p: *const libc::c_char) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: by the caller's contract.
    unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
}

fn passwd_of(pw: &libc::passwd) -> Passwd {
    // SAFETY: a passwd filled by getpw*_r has valid NUL-terminated (or null) strings.
    unsafe {
        Passwd {
            name: c_text(pw.pw_name),
            uid: pw.pw_uid,
            gid: pw.pw_gid,
            gecos: c_text(pw.pw_gecos),
            home: c_text(pw.pw_dir),
            shell: c_text(pw.pw_shell),
        }
    }
}

fn group_of(gr: &libc::group) -> GroupEntry {
    let mut members = Vec::new();
    // SAFETY: gr_mem of a group filled by getgr*_r is a null-terminated array of
    // NUL-terminated strings.
    unsafe {
        let mut m = gr.gr_mem;
        // macOS puts the array right behind the strings, at any address
        while !m.is_null() {
            let name = m.read_unaligned();
            if name.is_null() {
                break;
            }
            members.push(c_text(name));
            m = m.add(1);
        }
        GroupEntry {
            name: c_text(gr.gr_name),
            gid: gr.gr_gid,
            members,
        }
    }
}

enum Key<'a, T> {
    Id(T),
    Name(&'a str),
}

fn nss_passwd(k: Key<'_, u32>) -> Option<Passwd> {
    let name = match k {
        Key::Name(n) => Some(CString::new(n).ok()?),
        Key::Id(_) => None,
    };
    with_nss_buf(|buf| {
        let mut pw = std::mem::MaybeUninit::<libc::passwd>::uninit();
        let mut res: *mut libc::passwd = std::ptr::null_mut();
        // SAFETY: all pointers are valid for the given lengths; the call writes only into
        // `pw`/`buf` and sets `res` to `pw` on success or null otherwise.
        let r = unsafe {
            match (&k, &name) {
                (_, Some(c)) => libc::getpwnam_r(
                    c.as_ptr(),
                    pw.as_mut_ptr(),
                    buf.as_mut_ptr(),
                    buf.len(),
                    &mut res,
                ),
                (Key::Id(id), None) => {
                    libc::getpwuid_r(*id, pw.as_mut_ptr(), buf.as_mut_ptr(), buf.len(), &mut res)
                }
                (Key::Name(_), None) => unreachable!(),
            }
        };
        // SAFETY: on success `res` points to the initialized `pw`.
        (
            r,
            (r == 0 && !res.is_null()).then(|| passwd_of(unsafe { &*res })),
        )
    })
}

fn nss_grent(k: Key<'_, u32>) -> Option<GroupEntry> {
    let name = match k {
        Key::Name(n) => Some(CString::new(n).ok()?),
        Key::Id(_) => None,
    };
    with_nss_buf(|buf| {
        let mut gr = std::mem::MaybeUninit::<libc::group>::uninit();
        let mut res: *mut libc::group = std::ptr::null_mut();
        // SAFETY: as in `nss_passwd`, for getgr*_r.
        let r = unsafe {
            match (&k, &name) {
                (_, Some(c)) => libc::getgrnam_r(
                    c.as_ptr(),
                    gr.as_mut_ptr(),
                    buf.as_mut_ptr(),
                    buf.len(),
                    &mut res,
                ),
                (Key::Id(id), None) => {
                    libc::getgrgid_r(*id, gr.as_mut_ptr(), buf.as_mut_ptr(), buf.len(), &mut res)
                }
                (Key::Name(_), None) => unreachable!(),
            }
        };
        // SAFETY: on success `res` points to the initialized `gr`.
        (
            r,
            (r == 0 && !res.is_null()).then(|| group_of(unsafe { &*res })),
        )
    })
}

fn nss_grouplist(name: &str, gid: u32) -> Option<Vec<u32>> {
    let c = CString::new(name).ok()?;
    let mut n: libc::c_int = 64;
    loop {
        let mut v = vec![0 as libc::gid_t; usize::try_from(n).ok()?];
        let mut got = n;
        // SAFETY: `v` holds `got` ids; getgrouplist writes at most that many and stores the
        // number it needs in `got` (gid_t and macOS's c_int have the same size).
        #[allow(clippy::unnecessary_cast)]
        let r =
            unsafe { libc::getgrouplist(c.as_ptr(), gid as _, v.as_mut_ptr().cast(), &mut got) };
        if r >= 0 {
            v.truncate(usize::try_from(got).ok()?);
            #[allow(clippy::unnecessary_cast)]
            return Some(v.into_iter().map(|g| g as u32).collect());
        }
        if got <= n {
            n = n.checked_mul(4)?;
        } else {
            n = got;
        }
        if n > 1 << 20 {
            return None;
        }
    }
}

fn files_db(path: &str) -> Vec<u8> {
    std::fs::read(path).unwrap_or_default()
}

fn process_ids() -> io::Result<ProcessIds> {
    // SAFETY: getgroups(0, NULL) only returns the count.
    let n = unsafe { libc::getgroups(0, std::ptr::null_mut()) };
    if n < 0 {
        return Err(io::Error::last_os_error());
    }
    let mut groups = vec![0 as libc::gid_t; usize::try_from(n).unwrap_or(0)];
    // SAFETY: `groups` holds `n` ids.
    let m = unsafe { libc::getgroups(n, groups.as_mut_ptr()) };
    if m < 0 {
        return Err(io::Error::last_os_error());
    }
    groups.truncate(usize::try_from(m).unwrap_or(0));
    // SAFETY: these calls cannot fail and touch no memory.
    let (uid, euid, gid, egid) = unsafe {
        (
            libc::getuid(),
            libc::geteuid(),
            libc::getgid(),
            libc::getegid(),
        )
    };
    Ok(ProcessIds {
        uid,
        euid,
        gid,
        egid,
        groups,
    })
}

#[cfg(target_os = "linux")]
fn mounts() -> io::Result<Vec<MountEntry>> {
    Ok(crate::parse_mountinfo(&std::fs::read(
        "/proc/self/mountinfo",
    )?))
}

/// macOS (preview, owner 2026-12-12): `getfsstat(MNT_NOWAIT)`, in the kernel's order. A mount
/// has no id or parent there (numbered in order, parent 0); its device is its volume's id
/// (`f_fsid`'s first word, which is the `st_dev` of the files on it; macOS's major is the top
/// byte). Not the mount point's own `st_dev`: `/` is firmlinked to the Data volume and stats as
/// it (measured on a Mac), so `/` and `/System/Volumes/Data` looked like one device. Options `ro` or `rw`, plus `nosuid`, `nodev`,
/// `noexec` as set.
#[cfg(target_os = "macos")]
fn mounts() -> io::Result<Vec<MountEntry>> {
    fn text(b: &[libc::c_char]) -> Vec<u8> {
        b.iter()
            .take_while(|c| **c != 0)
            .map(|c| *c as u8)
            .collect()
    }
    // SAFETY: a null buffer asks for the count only.
    let n = unsafe { libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT) };
    if n < 0 {
        return Err(io::Error::last_os_error());
    }
    let mut v: Vec<libc::statfs> = Vec::with_capacity(n as usize + 8);
    let bytes = (v.capacity() * std::mem::size_of::<libc::statfs>()) as libc::c_int;
    // SAFETY: room for `capacity` entries, as `bytes` says; the kernel fills `n` of them.
    let n = unsafe { libc::getfsstat(v.as_mut_ptr(), bytes, libc::MNT_NOWAIT) };
    if n < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the kernel wrote `n` entries.
    unsafe { v.set_len(n as usize) };
    Ok(v.iter()
        .enumerate()
        .map(|(i, f)| {
            let target = text(&f.f_mntonname);
            // SAFETY: `fsid_t` is `[i32; 2]`, any bit pattern valid as `[u32; 2]`.
            let w: [u32; 2] = unsafe { std::mem::transmute(f.f_fsid) };
            let dev = (u64::from(w[0] >> 24 & 0xff), u64::from(w[0] & 0xff_ffff));
            let fl = f.f_flags;
            let mut options = String::from(if fl & libc::MNT_RDONLY as u32 != 0 {
                "ro"
            } else {
                "rw"
            });
            for (bit, name) in [
                (libc::MNT_NOSUID, "nosuid"),
                (libc::MNT_NODEV, "nodev"),
                (libc::MNT_NOEXEC, "noexec"),
            ] {
                if fl & bit as u32 != 0 {
                    options.push(',');
                    options.push_str(name);
                }
            }
            MountEntry {
                id: i as u64 + 1,
                parent: 0,
                dev,
                root: b"/".to_vec(),
                target,
                options,
                fstype: String::from_utf8_lossy(&text(&f.f_fstypename)).into_owned(),
                source: text(&f.f_mntfromname),
                super_options: String::new(),
            }
        })
        .collect())
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn mounts() -> io::Result<Vec<MountEntry>> {
    Err(io::Error::from(io::ErrorKind::Unsupported))
}

pub use crate::canon_unix::canonicalize;

pub fn exit_signal(st: &std::process::ExitStatus) -> Option<i32> {
    use std::os::unix::process::ExitStatusExt;
    st.signal()
}

impl Sys for PlatformSys {
    fn process_ids(&self) -> io::Result<ProcessIds> {
        process_ids()
    }

    fn passwd_by_uid(&self, uid: u32) -> Option<Passwd> {
        if STATIC {
            return crate::parse_passwd(&files_db("/etc/passwd"))
                .into_iter()
                .find(|p| p.uid == uid);
        }
        nss_passwd(Key::Id(uid))
    }

    fn passwd_by_name(&self, name: &str) -> Option<Passwd> {
        if STATIC {
            return crate::parse_passwd(&files_db("/etc/passwd"))
                .into_iter()
                .find(|p| p.name == name);
        }
        nss_passwd(Key::Name(name))
    }

    fn group_by_gid(&self, gid: u32) -> Option<GroupEntry> {
        if STATIC {
            return crate::parse_group(&files_db("/etc/group"))
                .into_iter()
                .find(|g| g.gid == gid);
        }
        nss_grent(Key::Id(gid))
    }

    fn group_by_name(&self, name: &str) -> Option<GroupEntry> {
        if STATIC {
            return crate::parse_group(&files_db("/etc/group"))
                .into_iter()
                .find(|g| g.name == name);
        }
        nss_grent(Key::Name(name))
    }

    fn user_groups(&self, name: &str, gid: u32) -> Option<Vec<u32>> {
        if STATIC {
            return Some(crate::grouplist(
                &crate::parse_group(&files_db("/etc/group")),
                name,
                gid,
            ));
        }
        nss_grouplist(name, gid)
    }

    fn mounts(&self) -> io::Result<Vec<MountEntry>> {
        mounts()
    }

    fn user_id(&self, name: &str) -> Option<u32> {
        if STATIC {
            return files_id(&PASSWD_NAMES, "/etc/passwd", name);
        }
        nss_user_id(name)
    }

    fn group_id(&self, name: &str) -> Option<u32> {
        if STATIC {
            return files_id(&GROUP_NAMES, "/etc/group", name);
        }
        nss_group_id(name)
    }

    fn access(&self, p: &Path, a: Access) -> io::Result<()> {
        let c = cpath(p)?;
        let m = match a {
            Access::Read => libc::R_OK,
            Access::Write => libc::W_OK,
            Access::Exec => libc::X_OK,
        };
        // SAFETY: `c` is a valid NUL-terminated path.
        check(unsafe { libc::access(c.as_ptr(), m) })
    }

    fn metadata(&self, p: &Path, follow: bool) -> io::Result<FileMeta> {
        let m = if follow {
            std::fs::metadata(p)?
        } else {
            std::fs::symlink_metadata(p)?
        };
        Ok(meta(&m))
    }

    fn file_metadata(&self, f: &File) -> io::Result<FileMeta> {
        Ok(meta(&f.metadata()?))
    }

    fn user_name(&self, uid: u32) -> Option<String> {
        if STATIC {
            return files_name(&PASSWD, "/etc/passwd", uid);
        }
        nss_cached(&NSS_USERS, uid, nss_user)
    }

    fn group_name(&self, gid: u32) -> Option<String> {
        if STATIC {
            return files_name(&GROUP, "/etc/group", gid);
        }
        nss_cached(&NSS_GROUPS, gid, nss_group)
    }

    fn is_terminal(&self, s: Stream) -> bool {
        use std::io::IsTerminal;
        // SAFETY: the standard descriptors outlive this call; `IsTerminal` only calls isatty.
        let fd = unsafe { BorrowedFd::borrow_raw(fd_of(s)) };
        fd.is_terminal()
    }

    fn stream_reader_gone(&self, s: Stream) -> bool {
        reader_gone(fd_of(s))
    }

    fn tty_name(&self, s: Stream) -> io::Result<Option<Vec<u8>>> {
        let mut buf = vec![0u8; 4096];
        // SAFETY: `buf` is valid for `buf.len()` bytes; ttyname_r writes a NUL-terminated
        // name into it or returns an error number.
        let r = unsafe { libc::ttyname_r(fd_of(s), buf.as_mut_ptr().cast(), buf.len()) };
        match r {
            0 => {
                let n = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
                buf.truncate(n);
                Ok(Some(buf))
            }
            libc::ENOTTY | libc::EBADF => Ok(None),
            e => Err(io::Error::from_raw_os_error(e)),
        }
    }

    fn host_id(&self) -> io::Result<u32> {
        host_id_from(std::fs::read("/etc/hostid").ok(), || {
            let mut h = vec![0u8; 256];
            // SAFETY: `h` is valid for `h.len()` bytes; gethostname NUL-terminates on success.
            if unsafe { libc::gethostname(h.as_mut_ptr().cast(), h.len()) } != 0 {
                return None;
            }
            let n = h.iter().position(|&b| b == 0)?;
            let name = std::str::from_utf8(&h[..n]).ok()?.to_string();
            use std::net::ToSocketAddrs;
            (name.as_str(), 0)
                .to_socket_addrs()
                .ok()?
                .find_map(|a| match a.ip() {
                    std::net::IpAddr::V4(v) => Some(v),
                    std::net::IpAddr::V6(_) => None,
                })
        })
    }

    fn login_uid(&self) -> io::Result<Option<u32>> {
        // api-0.124 (logname's review): a kernel without audit support has no such file;
        // that is "no login uid", as glibc's getlogin answers, not an error.
        match std::fs::read("/proc/self/loginuid") {
            Ok(b) => parse_loginuid(&b),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn pid_alive(&self, pid: u32) -> Option<bool> {
        let pid = libc::pid_t::try_from(pid).ok()?;
        if pid <= 0 {
            return None;
        }
        // SAFETY: signal 0 only checks that the process exists and may be signalled.
        let r = unsafe { libc::kill(pid, 0) };
        Some(r == 0 || io::Error::last_os_error().raw_os_error() == Some(libc::EPERM))
    }

    fn stream_identity(&self, s: Stream) -> Option<(u64, u64)> {
        let st = fstat_fd(fd_of(s))?;
        #[allow(clippy::unnecessary_cast)]
        Some((st.st_dev as u64, st.st_ino as u64))
    }

    fn stream_is_append(&self, s: Stream) -> bool {
        // SAFETY: F_GETFL takes no argument and only reads the descriptor's flags.
        let fl = unsafe { libc::fcntl(fd_of(s), libc::F_GETFL) };
        fl >= 0 && fl & libc::O_APPEND != 0
    }

    fn now_ns(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .and_then(|d| i64::try_from(d.as_nanos()).ok())
            .unwrap_or(0)
    }

    fn umask(&self) -> u32 {
        // SAFETY: umask cannot fail; we restore the previous value immediately. (The
        // race with another thread creating files in between is accepted, as in GNU.)
        unsafe {
            let old = libc::umask(0o022);
            libc::umask(old);
            #[allow(clippy::unnecessary_cast)]
            {
                old as u32
            }
        }
    }

    fn uname(&self) -> io::Result<UtsName> {
        let mut u = std::mem::MaybeUninit::<libc::utsname>::uninit();
        // SAFETY: `u` is valid for writes of a `utsname`; uname fills it on success.
        if unsafe { libc::uname(u.as_mut_ptr()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: uname returned 0, so it initialized `u`.
        let u = unsafe { u.assume_init() };
        let field = |f: &[libc::c_char]| -> Vec<u8> {
            f.iter()
                .take_while(|c| **c != 0)
                .map(|c| *c as u8) // c_char is i8 or u8 by target: the same byte
                .collect()
        };
        Ok(UtsName {
            sysname: field(&u.sysname),
            nodename: field(&u.nodename),
            release: field(&u.release),
            version: field(&u.version),
            machine: field(&u.machine),
        })
    }
}

pub fn errno_name(n: i32) -> Option<&'static str> {
    Some(match n {
        libc::EPERM => "EPERM",
        libc::ENOENT => "ENOENT",
        libc::EIO => "EIO",
        libc::EBADF => "EBADF",
        libc::EACCES => "EACCES",
        libc::EEXIST => "EEXIST",
        libc::EXDEV => "EXDEV",
        libc::ENOTDIR => "ENOTDIR",
        libc::EISDIR => "EISDIR",
        libc::EINVAL => "EINVAL",
        libc::EMFILE => "EMFILE",
        libc::EFBIG => "EFBIG",
        libc::ENOSPC => "ENOSPC",
        libc::ESPIPE => "ESPIPE",
        libc::EROFS => "EROFS",
        libc::EMLINK => "EMLINK",
        libc::EPIPE => "EPIPE",
        libc::ENAMETOOLONG => "ENAMETOOLONG",
        libc::ENOTEMPTY => "ENOTEMPTY",
        libc::ELOOP => "ELOOP",
        libc::EBUSY => "EBUSY",
        libc::ETXTBSY => "ETXTBSY",
        libc::EINTR => "EINTR",
        libc::EAGAIN => "EAGAIN",
        libc::ENOMEM => "ENOMEM",
        libc::ENXIO => "ENXIO",
        // api-0.57 (id's CONTRACT_REQUEST §1): strtoul's ERANGE, and the rest of the
        // errnos coreutils commonly reports. One name per number (EAGAIN = EWOULDBLOCK,
        // EOPNOTSUPP = ENOTSUP and EDEADLK = EDEADLOCK on Linux).
        libc::ERANGE => "ERANGE",
        libc::EDOM => "EDOM",
        libc::EOVERFLOW => "EOVERFLOW",
        libc::EOPNOTSUPP => "EOPNOTSUPP",
        libc::ENOSYS => "ENOSYS",
        libc::ENOTTY => "ENOTTY",
        libc::ENODEV => "ENODEV",
        libc::ESRCH => "ESRCH",
        libc::ECHILD => "ECHILD",
        libc::E2BIG => "E2BIG",
        libc::ENOEXEC => "ENOEXEC",
        libc::ENFILE => "ENFILE",
        libc::EFAULT => "EFAULT",
        libc::EDEADLK => "EDEADLK",
        libc::EILSEQ => "EILSEQ",
        libc::ESTALE => "ESTALE",
        libc::EDQUOT => "EDQUOT",
        libc::ETIMEDOUT => "ETIMEDOUT",
        libc::ECANCELED => "ECANCELED",
        _ => return None,
    })
}

pub fn on_interrupt(flag: Arc<AtomicBool>) -> io::Result<()> {
    crate::children::interrupt_cancels();
    signal_hook::flag::register(signal_hook::consts::SIGINT, flag).map(|_| ())
}

static STOP_SIGNAL: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

pub fn on_stop_signals(flag: Arc<AtomicBool>) -> io::Result<()> {
    crate::children::stop_signals_cancel();
    catch(&[libc::SIGINT, libc::SIGTERM], flag)
}

pub fn on_end_signals(flag: Arc<AtomicBool>) -> io::Result<()> {
    let caught: Vec<libc::c_int> = [libc::SIGINT, libc::SIGTERM, libc::SIGHUP]
        .into_iter()
        .filter(|s| !ignored(*s))
        .collect();
    crate::children::end_signals_cancel();
    catch(&caught, flag)
}

/// The signal is ignored (`nohup`, `trap '' HUP`, a shell's background job).
fn ignored(sig: libc::c_int) -> bool {
    // SAFETY: an all-zero sigaction is a valid value to be overwritten.
    let mut now: libc::sigaction = unsafe { std::mem::zeroed() };
    // SAFETY: a null new action only asks; `now` is valid for the write.
    let r = unsafe { libc::sigaction(sig, std::ptr::null(), &mut now) };
    r == 0 && now.sa_sigaction == libc::SIG_IGN
}

fn catch(signals: &[libc::c_int], flag: Arc<AtomicBool>) -> io::Result<()> {
    for &sig in signals {
        let f = flag.clone();
        let action = move || {
            STOP_SIGNAL.store(sig, std::sync::atomic::Ordering::SeqCst);
            f.store(true, std::sync::atomic::Ordering::SeqCst);
        };
        // SAFETY: the action only stores to atomics, which is async-signal-safe.
        unsafe { signal_hook_registry::register(sig, action) }?;
    }
    Ok(())
}

pub fn stop_signal() -> Option<i32> {
    match STOP_SIGNAL.load(std::sync::atomic::Ordering::SeqCst) {
        0 => None,
        s => Some(s),
    }
}

pub fn symlink(target: &Path, link: &Path, _kind: LinkKind) -> io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

pub fn set_mode(p: &Path, mode: u32, follow: bool) -> io::Result<()> {
    if follow {
        return std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode));
    }
    chmod_nofollow(libc::AT_FDCWD, &cpath(p)?, mode)
}

/// `fchmodat` that never goes through a link at `c`: a link is refused with `EOPNOTSUPP`
/// (Linux) or `ELOOP`, and nothing is changed.
///
/// Linux: `fchmodat2(AT_SYMLINK_NOFOLLOW)`, kernel 6.6+. Older kernels answer `ENOSYS`, and
/// so do the system-call filters of many container runtimes on a new one. Then the entry is
/// opened with `O_PATH | O_NOFOLLOW` and changed through `/proc/self/fd`, which is that very
/// file whatever its name means by now (glibc's own fallback). Only without `/proc` is it
/// `fstatat` and then `fchmodat`, GNU's `chmodat`, which a link swapped in between the two
/// can redirect.
fn chmod_nofollow(dir: libc::c_int, c: &std::ffi::CStr, mode: u32) -> io::Result<()> {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        /// `__NR_fchmodat2`: the same number on every architecture (unified table).
        const SYS_FCHMODAT2: libc::c_long = 452;
        // SAFETY: `c` is NUL-terminated and `dir` an open descriptor or `AT_FDCWD`; the
        // syscall takes (dirfd, path, mode, flags).
        let r = unsafe {
            libc::syscall(
                SYS_FCHMODAT2,
                dir,
                c.as_ptr(),
                mode as libc::mode_t,
                libc::AT_SYMLINK_NOFOLLOW,
            )
        };
        if r == 0 {
            return Ok(());
        }
        let e = io::Error::last_os_error();
        // EPERM is some older filters' answer; a real refusal comes back from the second way
        if !matches!(e.raw_os_error(), Some(libc::ENOSYS | libc::EPERM)) {
            return Err(e);
        }
        chmod_nofollow_by_fd(dir, c, mode)
    }
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    {
        // SAFETY: as above.
        check(unsafe {
            libc::fchmodat(
                dir,
                c.as_ptr(),
                mode as libc::mode_t,
                libc::AT_SYMLINK_NOFOLLOW,
            )
        })
    }
}

/// [`chmod_nofollow`] where the kernel, or a filter in front of it, has no `fchmodat2`.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn chmod_nofollow_by_fd(dir: libc::c_int, c: &std::ffi::CStr, mode: u32) -> io::Result<()> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    let flags = libc::O_PATH | libc::O_NOFOLLOW | libc::O_CLOEXEC;
    // SAFETY: `c` is NUL-terminated and `dir` an open descriptor or `AT_FDCWD`.
    let fd = unsafe { libc::openat(dir, c.as_ptr(), flags) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: just opened, and owned by nobody else.
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    let link = |flags: libc::c_int, at: libc::c_int, name: &std::ffi::CStr| -> io::Result<bool> {
        // SAFETY: an all-zero `stat` is a valid value of a plain C struct.
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        // SAFETY: `st` is writable, `name` NUL-terminated, `at` open.
        check(unsafe { libc::fstatat(at, name.as_ptr(), &mut st, flags) })?;
        Ok(st.st_mode & libc::S_IFMT == libc::S_IFLNK)
    };
    let refused = || io::Error::from_raw_os_error(libc::EOPNOTSUPP);
    if link(libc::AT_EMPTY_PATH, fd.as_raw_fd(), c"")? {
        return Err(refused());
    }
    let same = std::ffi::CString::new(format!("/proc/self/fd/{}", fd.as_raw_fd()))?;
    // SAFETY: `same` is NUL-terminated.
    let r = check(unsafe { libc::chmod(same.as_ptr(), mode as libc::mode_t) });
    match r {
        // no /proc here
        Err(e) if e.raw_os_error() == Some(libc::ENOENT) => {
            if link(libc::AT_SYMLINK_NOFOLLOW, dir, c)? {
                return Err(refused());
            }
            // SAFETY: as for the `openat`.
            check(unsafe { libc::fchmodat(dir, c.as_ptr(), mode as libc::mode_t, 0) })
        }
        r => r,
    }
}

pub fn set_owner(p: &Path, uid: Option<u32>, gid: Option<u32>, follow: bool) -> io::Result<()> {
    let c = cpath(p)?;
    let u = uid.map_or(libc::uid_t::MAX, |u| u as libc::uid_t);
    let g = gid.map_or(libc::gid_t::MAX, |g| g as libc::gid_t);
    // SAFETY: `c` is a valid NUL-terminated path; -1 (MAX) leaves an id unchanged.
    check(unsafe {
        if follow {
            libc::chown(c.as_ptr(), u, g)
        } else {
            libc::lchown(c.as_ptr(), u, g)
        }
    })
}

pub fn set_times(
    p: &Path,
    atime: crate::SetTime,
    mtime: crate::SetTime,
    follow: bool,
) -> io::Result<()> {
    let ts = [timespec(atime), timespec(mtime)];
    let c = cpath(p)?;
    let flags = if follow { 0 } else { libc::AT_SYMLINK_NOFOLLOW };
    // SAFETY: `c` is a valid path and `ts` points to two timespecs, as utimensat requires.
    check(unsafe { libc::utimensat(libc::AT_FDCWD, c.as_ptr(), ts.as_ptr(), flags) })
}

/// A time as `utimensat` takes it.
fn timespec(t: crate::SetTime) -> libc::timespec {
    use crate::SetTime as T;
    match t {
        T::At { secs, nanos } => libc::timespec {
            tv_sec: secs as _, // time_t: i64 on every 64-bit target (libc deprecates the alias on musl)
            tv_nsec: nanos.min(999_999_999) as _,
        },
        T::Keep => libc::timespec {
            tv_sec: 0,
            tv_nsec: libc::UTIME_OMIT,
        },
        T::Now => libc::timespec {
            tv_sec: 0,
            tv_nsec: libc::UTIME_NOW,
        },
    }
}

pub fn terminal_size(s: crate::Stream) -> Option<(u16, u16)> {
    let fd = match s {
        crate::Stream::Stdin => libc::STDIN_FILENO,
        crate::Stream::Stdout => libc::STDOUT_FILENO,
        crate::Stream::Stderr => libc::STDERR_FILENO,
    };
    // SAFETY: TIOCGWINSZ writes one `winsize` into the struct we own; a descriptor that is
    // not a terminal fails with ENOTTY and leaves it unread.
    let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
    let r = unsafe { libc::ioctl(fd, libc::TIOCGWINSZ, &mut ws) };
    (r == 0).then_some((ws.ws_col, ws.ws_row))
}

#[cfg(target_os = "linux")]
pub fn open_tmpfile(dir: &Path, mode: u32) -> io::Result<Option<(File, File)>> {
    let w = match std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .mode(mode)
        .custom_flags(libc::O_TMPFILE)
        .open(dir)
    {
        Ok(f) => f,
        // not supported by this kernel or file system: the caller's fallback
        Err(e)
            if matches!(
                e.raw_os_error(),
                Some(libc::EOPNOTSUPP | libc::EISDIR | libc::EINVAL | libc::ENOSYS)
            ) =>
        {
            return Ok(None);
        }
        Err(e) => return Err(e),
    };
    use std::os::fd::AsRawFd;
    let r = match File::open(format!("/proc/self/fd/{}", w.as_raw_fd())) {
        Ok(r) => r,
        // no /proc: the writer is dropped, and with it the unnamed file
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    Ok(Some((w, r)))
}

#[cfg(not(target_os = "linux"))]
pub fn open_tmpfile(_dir: &Path, _mode: u32) -> io::Result<Option<(File, File)>> {
    Ok(None)
}

pub fn open_read_nofollow(p: &Path) -> io::Result<File> {
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(p)
}

/// See [`crate::open_read_ready`].
pub fn open_read_ready(p: &Path, follow: bool) -> io::Result<File> {
    let nofollow = if follow { 0 } else { libc::O_NOFOLLOW };
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(nofollow | libc::O_NONBLOCK)
        .open(p)
}

/// The type bits of what `mknod` makes.
fn node_type(kind: crate::FileKind) -> io::Result<libc::mode_t> {
    use crate::FileKind as K;
    Ok(match kind {
        K::Fifo => libc::S_IFIFO,
        K::Char => libc::S_IFCHR,
        K::Block => libc::S_IFBLK,
        K::Socket => libc::S_IFSOCK,
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "mknod makes a FIFO, a device or a socket",
            ));
        }
    })
}

pub fn mknod(p: &Path, kind: crate::FileKind, mode: u32, rdev: u64) -> io::Result<()> {
    let t = node_type(kind)?;
    let c = cpath(p)?;
    // SAFETY: `c` is a valid NUL-terminated path for the duration of the call.
    check(unsafe {
        libc::mknod(
            c.as_ptr(),
            t | (mode as libc::mode_t & 0o7777),
            rdev as libc::dev_t,
        )
    })
}

// Extended attributes (api-0.90, cp's CONTRACT_REQUEST §2). Linux has l*xattr for "do not
// follow"; macOS takes an options argument (XATTR_NOFOLLOW) and a position (0).
#[cfg(target_os = "linux")]
mod xa {
    use std::ffi::CStr;
    pub unsafe fn list(c: &CStr, buf: *mut libc::c_char, n: usize, follow: bool) -> isize {
        // SAFETY (callers): `c` is NUL-terminated; `buf` has room for `n` bytes (or is null with n 0).
        unsafe {
            if follow {
                libc::listxattr(c.as_ptr(), buf, n)
            } else {
                libc::llistxattr(c.as_ptr(), buf, n)
            }
        }
    }
    pub unsafe fn get(
        c: &CStr,
        name: &CStr,
        buf: *mut libc::c_void,
        n: usize,
        follow: bool,
    ) -> isize {
        unsafe {
            if follow {
                libc::getxattr(c.as_ptr(), name.as_ptr(), buf, n)
            } else {
                libc::lgetxattr(c.as_ptr(), name.as_ptr(), buf, n)
            }
        }
    }
    pub unsafe fn set(c: &CStr, name: &CStr, v: &[u8], follow: bool) -> libc::c_int {
        unsafe {
            let (vp, vn) = (v.as_ptr() as *const libc::c_void, v.len());
            if follow {
                libc::setxattr(c.as_ptr(), name.as_ptr(), vp, vn, 0)
            } else {
                libc::lsetxattr(c.as_ptr(), name.as_ptr(), vp, vn, 0)
            }
        }
    }
    pub unsafe fn flist(fd: libc::c_int, buf: *mut libc::c_char, n: usize) -> isize {
        unsafe { libc::flistxattr(fd, buf, n) }
    }
    pub unsafe fn fget(fd: libc::c_int, name: &CStr, buf: *mut libc::c_void, n: usize) -> isize {
        unsafe { libc::fgetxattr(fd, name.as_ptr(), buf, n) }
    }
    pub unsafe fn fset(fd: libc::c_int, name: &CStr, v: &[u8]) -> libc::c_int {
        unsafe { libc::fsetxattr(fd, name.as_ptr(), v.as_ptr().cast(), v.len(), 0) }
    }
}
#[cfg(target_os = "macos")]
mod xa {
    use std::ffi::CStr;
    fn opt(follow: bool) -> libc::c_int {
        if follow { 0 } else { libc::XATTR_NOFOLLOW }
    }
    pub unsafe fn list(c: &CStr, buf: *mut libc::c_char, n: usize, follow: bool) -> isize {
        unsafe { libc::listxattr(c.as_ptr(), buf, n, opt(follow)) }
    }
    pub unsafe fn get(
        c: &CStr,
        name: &CStr,
        buf: *mut libc::c_void,
        n: usize,
        follow: bool,
    ) -> isize {
        unsafe { libc::getxattr(c.as_ptr(), name.as_ptr(), buf, n, 0, opt(follow)) }
    }
    pub unsafe fn set(c: &CStr, name: &CStr, v: &[u8], follow: bool) -> libc::c_int {
        unsafe {
            libc::setxattr(
                c.as_ptr(),
                name.as_ptr(),
                v.as_ptr() as *const libc::c_void,
                v.len(),
                0,
                opt(follow),
            )
        }
    }
    pub unsafe fn flist(fd: libc::c_int, buf: *mut libc::c_char, n: usize) -> isize {
        unsafe { libc::flistxattr(fd, buf, n, 0) }
    }
    pub unsafe fn fget(fd: libc::c_int, name: &CStr, buf: *mut libc::c_void, n: usize) -> isize {
        unsafe { libc::fgetxattr(fd, name.as_ptr(), buf, n, 0, 0) }
    }
    pub unsafe fn fset(fd: libc::c_int, name: &CStr, v: &[u8]) -> libc::c_int {
        unsafe { libc::fsetxattr(fd, name.as_ptr(), v.as_ptr().cast(), v.len(), 0, 0) }
    }
}

/// Reads a size-then-fill syscall into a buffer, again while the value grows in between
/// (`ERANGE`), as GNU's `attr_copy_file` does.
fn sized(mut call: impl FnMut(*mut u8, usize) -> isize) -> io::Result<Vec<u8>> {
    loop {
        let n = call(std::ptr::null_mut(), 0);
        if n < 0 {
            return Err(io::Error::last_os_error());
        }
        let mut buf = vec![0u8; n as usize];
        let m = call(buf.as_mut_ptr(), buf.len());
        if m >= 0 {
            buf.truncate(m as usize);
            return Ok(buf);
        }
        let e = io::Error::last_os_error();
        if e.raw_os_error() != Some(libc::ERANGE) {
            return Err(e);
        }
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub fn xattrs(p: &Path, follow: bool) -> io::Result<Vec<(Vec<u8>, Vec<u8>)>> {
    let c = cpath(p)?;
    // SAFETY: `c` and the name are NUL-terminated and live across the calls; `all_xattrs`
    // passes a buffer of exactly the length it names (or null with 0).
    all_xattrs(
        |b, n| unsafe { xa::list(&c, b as *mut libc::c_char, n, follow) },
        |name, b, n| unsafe { xa::get(&c, name, b as *mut libc::c_void, n, follow) },
    )
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn fd_xattrs(fd: RawFd) -> io::Result<Vec<(Vec<u8>, Vec<u8>)>> {
    // SAFETY: as in `xattrs`, and `fd` is open.
    all_xattrs(
        |b, n| unsafe { xa::flist(fd, b as *mut libc::c_char, n) },
        |name, b, n| unsafe { xa::fget(fd, name, b as *mut libc::c_void, n) },
    )
}
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn set_fd_xattr(fd: RawFd, name: &[u8], value: &[u8]) -> io::Result<()> {
    let cn = CString::new(name).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    // SAFETY: `cn` is NUL-terminated, `value` a live slice, the descriptor open.
    check(unsafe { xa::fset(fd, &cn, value) })
}
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn fd_xattrs(_fd: RawFd) -> io::Result<Vec<(Vec<u8>, Vec<u8>)>> {
    Err(io::Error::from_raw_os_error(libc::ENOTSUP))
}
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn set_fd_xattr(_fd: RawFd, _name: &[u8], _value: &[u8]) -> io::Result<()> {
    Err(io::Error::from_raw_os_error(libc::ENOTSUP))
}
pub fn file_xattrs(f: &File) -> io::Result<Vec<(Vec<u8>, Vec<u8>)>> {
    use std::os::fd::AsRawFd;
    fd_xattrs(f.as_raw_fd())
}
pub fn set_file_xattr(f: &File, name: &[u8], value: &[u8]) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    set_fd_xattr(f.as_raw_fd(), name, value)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn all_xattrs(
    list: impl Fn(*mut u8, usize) -> isize,
    get: impl Fn(&std::ffi::CStr, *mut u8, usize) -> isize,
) -> io::Result<Vec<(Vec<u8>, Vec<u8>)>> {
    let names = sized(list)?;
    let mut out = Vec::new();
    for name in names.split(|&b| b == 0).filter(|n| !n.is_empty()) {
        let cn = CString::new(name).map_err(|_| io::Error::from(io::ErrorKind::InvalidData))?;
        match sized(|b, n| get(&cn, b, n)) {
            Ok(v) => out.push((name.to_vec(), v)),
            // removed between the list and the read: it is not there to copy
            Err(e) if e.raw_os_error() == Some(ENOATTR) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(out)
}
#[cfg(target_os = "linux")]
const ENOATTR: i32 = libc::ENODATA;
#[cfg(target_os = "macos")]
const ENOATTR: i32 = libc::ENOATTR;

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub fn set_xattr(p: &Path, name: &[u8], value: &[u8], follow: bool) -> io::Result<()> {
    let c = cpath(p)?;
    let cn = CString::new(name).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    // SAFETY: both strings are NUL-terminated; `value` is a live slice.
    check(unsafe { xa::set(&c, &cn, value, follow) })
}
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn xattrs(_p: &Path, _follow: bool) -> io::Result<Vec<(Vec<u8>, Vec<u8>)>> {
    Err(io::Error::from_raw_os_error(libc::ENOTSUP))
}
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn set_xattr(_p: &Path, _name: &[u8], _value: &[u8], _follow: bool) -> io::Result<()> {
    Err(io::Error::from_raw_os_error(libc::ENOTSUP))
}

pub fn close_file(f: File) -> io::Result<()> {
    use std::os::fd::IntoRawFd;
    let fd = f.into_raw_fd();
    // SAFETY: `fd` was just taken from the File, so it is open and owned here; it is not
    // used again whatever close answers (POSIX leaves it closed even on EINTR on Linux).
    check(unsafe { libc::close(fd) })
}

pub fn set_file_mode(f: &File, mode: u32) -> io::Result<()> {
    f.set_permissions(std::fs::Permissions::from_mode(mode))
}

pub fn set_file_owner(f: &File, uid: Option<u32>, gid: Option<u32>) -> io::Result<()> {
    std::os::unix::fs::fchown(f, uid, gid)
}

pub fn set_file_times(f: &File, atime: crate::SetTime, mtime: crate::SetTime) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    let ts = [timespec(atime), timespec(mtime)];
    // SAFETY: the descriptor is open and `ts` points to two timespecs, as futimens requires.
    check(unsafe { libc::futimens(f.as_raw_fd(), ts.as_ptr()) })
}

pub fn sized_file(f: &File) -> Option<(u64, u64)> {
    let m = f.metadata().ok()?;
    if !m.file_type().is_file() {
        return None;
    }
    let b = m.blksize();
    Some((m.len(), if b == 0 || b > (1 << 29) { 512 } else { b }))
}

pub fn page_size() -> u64 {
    // SAFETY: sysconf has no preconditions.
    let n = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    if n > 0 { n as u64 } else { 4096 }
}

/// `getrandom(2)` with no flags (blocks only until the kernel pool is first initialised),
/// retried on `EINTR` and short reads, as gnulib's `getrandom` wrapper is used by
/// `tempname.c`. A kernel without the call (`ENOSYS`, before 3.17) falls back to
/// `/dev/urandom`.
///
/// This goes through `syscall(SYS_getrandom)`, not the libc function. std declares
/// `getrandom` as a *weak* symbol; under fat LTO LLVM merges that declaration with
/// libc's, and in the static non-PIE release link a weak reference does not pull
/// `getrandom.o` out of `libc.a`, so the symbol resolved to address 0 and the first call
/// segfaulted (api-0.49, found by the mktemp G10 bench). `syscall` is a strong symbol.
#[cfg(any(target_os = "linux", target_os = "android"))]
pub fn secure_random(buf: &mut [u8]) -> io::Result<()> {
    let mut done = 0;
    while done < buf.len() {
        let rest = &mut buf[done..];
        // SAFETY: the pointer and length describe `rest`, a live, writable slice;
        // getrandom(2) writes at most `rest.len()` bytes into it.
        let n = unsafe {
            libc::syscall(
                libc::SYS_getrandom,
                rest.as_mut_ptr(),
                rest.len(),
                0 as libc::c_uint,
            )
        };
        if n < 0 {
            let e = io::Error::last_os_error();
            match e.raw_os_error() {
                Some(libc::EINTR) => continue,
                Some(libc::ENOSYS) => return urandom(rest),
                _ => return Err(e),
            }
        }
        done += n as usize;
    }
    Ok(())
}

/// The kernel CSPRNG through `/dev/urandom`.
fn urandom(buf: &mut [u8]) -> io::Result<()> {
    use std::io::Read;
    File::open("/dev/urandom")?.read_exact(buf)
}

/// Other Unix systems: the kernel CSPRNG through `/dev/urandom`.
#[cfg(not(any(target_os = "linux", target_os = "android")))]
pub fn secure_random(buf: &mut [u8]) -> io::Result<()> {
    urandom(buf)
}

/// Linux and Android: `statfs(2)`, which (unlike `statvfs`) carries `f_type`.
#[cfg(any(target_os = "linux", target_os = "android"))]
pub fn statfs(p: &Path) -> io::Result<FsStats> {
    let c = cpath(p)?;
    let mut st = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: `c` is a valid path and `st` a valid out-pointer for one statfs.
    check(unsafe { libc::statfs(c.as_ptr(), st.as_mut_ptr()) })?;
    // SAFETY: statfs returned 0, so `st` is initialized.
    let st = unsafe { st.assume_init() };
    // `fsid_t` is two `int`s whose field the libc crate keeps private; GNU reads them as
    // words and puts the first one high (stat.c:877-892).
    // SAFETY: `fsid_t` is `[c_int; 2]`, 8 bytes, any bit pattern valid as `[u32; 2]`.
    let w: [u32; 2] = unsafe { std::mem::transmute(st.f_fsid) };
    #[allow(clippy::unnecessary_cast)]
    let (bsize, frsize) = (st.f_bsize as u64, st.f_frsize as u64);
    #[allow(clippy::unnecessary_cast)]
    Ok(FsStats {
        block_size: if frsize == 0 { bsize } else { frsize },
        blocks: st.f_blocks as u64,
        blocks_free: st.f_bfree as u64,
        blocks_avail: st.f_bavail as u64,
        files: st.f_files as u64,
        files_free: st.f_ffree as u64,
        io_size: bsize,
        fsid: Some((u64::from(w[0]) << 32) | u64::from(w[1])),
        name_max: Some(st.f_namelen as u64),
        // `f_type` is signed on some targets; the magic is its bit pattern (GNU `%lx`).
        fs_type: Some(st.f_type as u64 & 0xffff_ffff),
        mount_point: None,
    })
}

/// macOS (preview, owner 2026-12-12): `statfs(2)`, as macOS's own `df`. On APFS its `f_bfree`
/// is the volume's own (blocks minus what this volume uses) and `f_bavail` the container's free
/// space, so Used is the volume's; `statvfs` gives the whole container's use for every volume
/// (measured on a Mac: 375G used on each, where macOS's df shows 13Gi on `/`).
#[cfg(target_os = "macos")]
pub fn statfs(p: &Path) -> io::Result<FsStats> {
    let c = cpath(p)?;
    let mut st = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: `c` is a valid path and `st` a valid out-pointer for one statfs.
    check(unsafe { libc::statfs(c.as_ptr(), st.as_mut_ptr()) })?;
    // SAFETY: statfs returned 0, so `st` is initialized.
    let st = unsafe { st.assume_init() };
    // SAFETY: `fsid_t` is `[i32; 2]`, 8 bytes, any bit pattern valid as `[u32; 2]`.
    let w: [u32; 2] = unsafe { std::mem::transmute(st.f_fsid) };
    let bs = u64::from(st.f_bsize).max(1);
    // APFS volumes share their container: statfs's free count is the container's, the same on
    // every volume. macOS's df takes the volume's own use from ATTR_VOL_SPACEUSED (measured on
    // a Mac: `/` 13 GiB, Data 347 GiB, where blocks - free gave 375 GiB on each); so do we.
    let blocks_free = match volume_space_used(&c) {
        Some(used) => st.f_blocks.saturating_sub(used / bs),
        None => st.f_bfree,
    };
    let mount_point: Vec<u8> = st
        .f_mntonname
        .iter()
        .take_while(|c| **c != 0)
        .map(|c| *c as u8)
        .collect();
    Ok(FsStats {
        block_size: bs,
        blocks: st.f_blocks,
        blocks_free,
        blocks_avail: st.f_bavail,
        files: st.f_files,
        files_free: st.f_ffree,
        io_size: st.f_iosize.max(0) as u64,
        fsid: Some((u64::from(w[0]) << 32) | u64::from(w[1])),
        // statfs has no name length; macOS's file systems allow 255 bytes
        name_max: Some(255),
        fs_type: Some(u64::from(st.f_type)),
        mount_point: (!mount_point.is_empty()).then_some(mount_point),
    })
}

/// The bytes a volume itself uses (`getattrlist`, `ATTR_VOL_SPACEUSED`); `None` when the file
/// system does not say.
#[cfg(target_os = "macos")]
fn volume_space_used(c: &std::ffi::CStr) -> Option<u64> {
    let mut al = libc::attrlist {
        bitmapcount: libc::ATTR_BIT_MAP_COUNT,
        reserved: 0,
        commonattr: 0,
        volattr: libc::ATTR_VOL_INFO | libc::ATTR_VOL_SPACEUSED,
        dirattr: 0,
        fileattr: 0,
        forkattr: 0,
    };
    // the reply: its length (u32), then the one attribute (off_t)
    #[repr(C, packed(4))]
    struct Reply {
        len: u32,
        used: i64,
    }
    let mut r = Reply { len: 0, used: 0 };
    // SAFETY: a valid path, one attrlist, and a reply buffer of the size given.
    let n = unsafe {
        libc::getattrlist(
            c.as_ptr(),
            (&mut al as *mut libc::attrlist).cast(),
            (&mut r as *mut Reply).cast(),
            std::mem::size_of::<Reply>(),
            0,
        )
    };
    let (len, used) = (r.len, r.used);
    (n == 0 && len as usize >= std::mem::size_of::<Reply>() && used >= 0).then_some(used as u64)
}

/// Other Unix systems: `statvfs(3)`, which has no type magic.
#[cfg(not(any(target_os = "linux", target_os = "android", target_os = "macos")))]
pub fn statfs(p: &Path) -> io::Result<FsStats> {
    let c = cpath(p)?;
    let mut st = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: `c` is a valid path and `st` a valid out-pointer for one statvfs.
    check(unsafe { libc::statvfs(c.as_ptr(), st.as_mut_ptr()) })?;
    // SAFETY: statvfs returned 0, so `st` is initialized.
    let st = unsafe { st.assume_init() };
    #[allow(clippy::unnecessary_cast)]
    let (bsize, frsize) = (st.f_bsize as u64, st.f_frsize as u64);
    #[allow(clippy::unnecessary_cast)]
    Ok(FsStats {
        block_size: if frsize == 0 { bsize } else { frsize },
        blocks: st.f_blocks as u64,
        blocks_free: st.f_bfree as u64,
        blocks_avail: st.f_bavail as u64,
        files: st.f_files as u64,
        files_free: st.f_ffree as u64,
        io_size: bsize,
        fsid: Some(st.f_fsid as u64),
        name_max: Some(st.f_namemax as u64),
        fs_type: None,
        mount_point: None,
    })
}

pub fn dev_major(dev: u64) -> Option<u64> {
    #[allow(clippy::unnecessary_cast, clippy::useless_conversion)]
    Some(libc::major(dev as libc::dev_t) as u64)
}

pub fn dev_minor(dev: u64) -> Option<u64> {
    #[allow(clippy::unnecessary_cast, clippy::useless_conversion)]
    Some(libc::minor(dev as libc::dev_t) as u64)
}

pub fn makedev(major: u64, minor: u64) -> Option<u64> {
    let (ma, mi) = (u32::try_from(major).ok()?, u32::try_from(minor).ok()?);
    #[allow(clippy::unnecessary_cast, clippy::useless_conversion)]
    let d = libc::makedev(ma as _, mi as _) as u64;
    // a platform whose dev_t is narrower (macOS: 8-bit major, 24-bit minor) loses bits
    (dev_major(d) == Some(major) && dev_minor(d) == Some(minor)).then_some(d)
}

pub fn sync_all_filesystems() {
    // SAFETY: sync(2) takes no arguments and cannot fail.
    unsafe { libc::sync() }
}

pub fn open_for_sync(p: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    let f = match std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(p)
    {
        Ok(f) => f,
        Err(e) if e.raw_os_error() == Some(libc::EACCES) => std::fs::OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(p)
            .map_err(|_| e)?,
        Err(e) => return Err(e),
    };
    use std::os::fd::AsRawFd;
    let fd = f.as_raw_fd();
    // SAFETY: `fd` is open for the duration of both calls.
    let flags = check_ret(unsafe { libc::fcntl(fd, libc::F_GETFL) })?;
    check_ret(unsafe { libc::fcntl(fd, libc::F_SETFL, flags & !libc::O_NONBLOCK) })?;
    Ok(f)
}

fn check_ret(r: libc::c_int) -> io::Result<libc::c_int> {
    if r < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(r)
    }
}

pub fn sync_file_system(f: &File) -> io::Result<()> {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        use std::os::fd::AsRawFd;
        // SAFETY: the descriptor is open for the duration of the call.
        check_ret(unsafe { libc::syncfs(f.as_raw_fd()) }).map(|_| ())
    }
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    {
        let _ = f;
        sync_all_filesystems();
        Ok(())
    }
}

pub fn create_dir_mode(p: &Path, mode: Option<u32>) -> io::Result<()> {
    let mut b = std::fs::DirBuilder::new();
    if let Some(m) = mode {
        b.mode(m);
    }
    b.create(p)
}

pub fn open_write(p: &Path, o: &std::fs::OpenOptions, mode: Option<u32>) -> io::Result<File> {
    let mut o = o.clone();
    if let Some(m) = mode {
        o.mode(m);
    }
    o.open(p)
}

pub fn inherit_stream(s: Stream) -> io::Result<std::process::Stdio> {
    // SAFETY: the standard descriptors are open for the life of the process; we duplicate
    // the descriptor, so dropping the child's handle never closes ours.
    let fd = unsafe { BorrowedFd::borrow_raw(fd_of(s)) };
    Ok(std::process::Stdio::from(fd.try_clone_to_owned()?))
}

pub fn stream_file(s: Stream) -> Option<File> {
    // SAFETY: the standard descriptors are open for the life of the process; the File owns
    // a duplicate, so dropping it never closes ours.
    let fd = unsafe { BorrowedFd::borrow_raw(fd_of(s)) };
    fd.try_clone_to_owned().ok().map(File::from)
}

pub fn create_private(p: &std::path::Path, contents: &[u8]) -> io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(p)?;
    f.write_all(contents)
}

#[cfg(target_os = "linux")]
pub fn memory_file(contents: &[u8]) -> io::Result<File> {
    use std::io::{Seek as _, Write as _};
    let fd = rustix::fs::memfd_create("gvnix", rustix::fs::MemfdFlags::CLOEXEC)?;
    let mut f = File::from(fd);
    f.write_all(contents)?;
    f.rewind()?;
    Ok(f)
}

#[cfg(not(target_os = "linux"))]
pub fn memory_file(_: &[u8]) -> io::Result<File> {
    Err(io::ErrorKind::Unsupported.into())
}

pub fn pass_to_child(cmd: &mut std::process::Command, f: &File) -> io::Result<String> {
    use std::os::fd::AsRawFd as _;
    use std::os::unix::process::CommandExt as _;
    let fd = f.as_raw_fd();
    // SAFETY: runs in the child between fork and exec, where only async-signal-safe calls are
    // allowed: fcntl is one, and it changes a flag of the child's own copy of the descriptor.
    unsafe {
        cmd.pre_exec(move || {
            if libc::fcntl(fd, libc::F_SETFD, 0) < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    Ok(format!("/dev/fd/{fd}"))
}

pub fn ask_unseen(prompt: &str) -> io::Result<Option<String>> {
    use nix::sys::termios::{LocalFlags, SetArg, tcgetattr, tcsetattr};
    use std::io::{BufRead as _, Write as _};
    let Ok(mut tty) = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty")
    else {
        return Ok(None);
    };
    let old = tcgetattr(&tty)?;
    let mut quiet = old.clone();
    quiet.local_flags.remove(LocalFlags::ECHO);
    tcsetattr(&tty, SetArg::TCSAFLUSH, &quiet)?;
    let mut line = String::new();
    let r = tty
        .write_all(prompt.as_bytes())
        .and_then(|()| io::BufReader::new(&tty).read_line(&mut line));
    let back = tcsetattr(&tty, SetArg::TCSANOW, &old);
    let _ = tty.write_all(b"\n");
    r?;
    back?;
    line.truncate(line.trim_end_matches(['\n', '\r']).len());
    Ok(Some(line))
}

/// Only its owner may use it: 0600, a directory 0700.
pub fn make_private(p: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    let mode = if std::fs::symlink_metadata(p)?.is_dir() {
        0o700
    } else {
        0o600
    };
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode))
}

pub fn create_private_dir(p: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt as _;
    std::fs::DirBuilder::new().mode(0o700).create(p)
}

/// The zone is a file here (`/etc/localtime`).
pub fn zone_rule() -> Option<String> {
    None
}

/// `uptime` counts them in the system's own files here.
pub fn signed_in_users() -> Option<u64> {
    None
}

pub fn euid() -> Option<u32> {
    // SAFETY: geteuid cannot fail and touches no memory.
    Some(unsafe { libc::geteuid() })
}

pub fn inherited_fd(n: i32) -> io::Result<File> {
    // SAFETY: F_GETFD only asks whether `n` is an open descriptor; nothing is read or written.
    if n < 0 || unsafe { libc::fcntl(n, libc::F_GETFD) } < 0 {
        return Err(io::Error::from_raw_os_error(libc::EBADF));
    }
    // SAFETY: `n` was just checked to be open; the File owns a duplicate, so dropping it never
    // closes the shell's descriptor.
    let fd = unsafe { BorrowedFd::borrow_raw(n) };
    Ok(File::from(fd.try_clone_to_owned()?))
}

pub fn signal_of(st: &std::process::ExitStatus) -> Option<u8> {
    use std::os::unix::process::ExitStatusExt;
    st.signal().and_then(|s| u8::try_from(s).ok())
}

pub fn interrupt(child: &mut std::process::Child) -> io::Result<()> {
    let pid = libc::pid_t::try_from(child.id()).map_err(io::Error::other)?;
    // SAFETY: kill only sends a signal to our own child; no memory is involved.
    check(unsafe { libc::kill(pid, libc::SIGINT) })
}

pub fn is_append(f: &File) -> bool {
    use std::os::fd::AsRawFd;
    // SAFETY: F_GETFL only reads the descriptor's flags.
    let fl = unsafe { libc::fcntl(f.as_raw_fd(), libc::F_GETFL) };
    fl >= 0 && fl & libc::O_APPEND != 0
}

pub fn read_dir_raw(
    p: &Path,
) -> io::Result<Box<dyn Iterator<Item = io::Result<crate::RawDirEntry>>>> {
    use nix::dir::{Dir, Type};
    use nix::fcntl::OFlag;
    use nix::sys::stat::Mode;
    use std::os::unix::ffi::OsStringExt;
    let d = Dir::open(
        p,
        OFlag::O_RDONLY | OFlag::O_DIRECTORY | OFlag::O_CLOEXEC,
        Mode::empty(),
    )
    .map_err(io::Error::from)?;
    let mut failed = false;
    Ok(Box::new(d.into_iter().map_while(move |e| {
        if failed {
            return None;
        }
        Some(match e {
            Ok(e) => Ok(crate::RawDirEntry {
                name: std::ffi::OsString::from_vec(e.file_name().to_bytes().to_vec()),
                kind: e.file_type().map(|t| match t {
                    Type::Directory => FileKind::Dir,
                    Type::File => FileKind::File,
                    Type::Symlink => FileKind::Symlink,
                    Type::Fifo => FileKind::Fifo,
                    Type::Socket => FileKind::Socket,
                    Type::BlockDevice => FileKind::Block,
                    Type::CharacterDevice => FileKind::Char,
                }),
                inode: Some(e.ino()),
            }),
            Err(e) => {
                failed = true;
                Err(io::Error::from(e))
            }
        })
    })))
}

#[cfg(test)]
mod db_tests {
    use super::parse_db;

    /// An id is looked up once, found or not (GNU's idcache).
    #[test]
    fn nss_lookups_are_cached_hits_and_misses() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static CACHE: std::sync::OnceLock<super::IdCache> = std::sync::OnceLock::new();
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        fn look(id: u32) -> Option<String> {
            CALLS.fetch_add(1, Ordering::SeqCst);
            (id == 7).then(|| "seven".to_string())
        }
        for _ in 0..3 {
            assert_eq!(super::nss_cached(&CACHE, 7, look).as_deref(), Some("seven"));
            assert_eq!(super::nss_cached(&CACHE, 8, look), None);
        }
        assert_eq!(CALLS.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn the_files_database() {
        let m = parse_db(
            b"root:x:0:0:root:/root:/bin/bash\n# comment\n+nis\nbob:x:1000:1000::/home/bob:/bin/sh\nalias:x:1000:1000::/:/bin/sh\nbad:x:notanumber:0\n:x:5:5\nshort\n",
        );
        assert_eq!(m.get(&0).map(String::as_str), Some("root"));
        assert_eq!(
            m.get(&1000).map(String::as_str),
            Some("bob"),
            "the first entry wins"
        );
        assert_eq!(m.len(), 2);
    }
}

#[cfg(test)]
mod reader_gone_tests {
    #[test]
    fn a_pipe_without_reader_is_gone() {
        let mut fds = [0; 2];
        // Close-on-exec from the start, so no child of another test keeps the read end
        // for its lifetime. A child still holds it from its `fork` to its `exec`, and other
        // tests here fork (`pid_tests`; the `pre_exec` spawn below forces a real `fork`):
        // main's CI at 986f60a failed so, 2 runs in 200 with the whole binary, never alone.
        // So the closed reader is waited for, at most 5 s, instead of asked about once.
        #[cfg(any(target_os = "linux", target_os = "android"))]
        // SAFETY: a fresh pipe; both ends are closed below.
        assert_eq!(unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) }, 0);
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        {
            // SAFETY: a fresh pipe whose two descriptors are ours.
            assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
            for fd in fds {
                // SAFETY: `fd` is one of the descriptors just made.
                unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) };
            }
        }
        assert!(!super::reader_gone(fds[1]), "reader still open");
        // SAFETY: closing our own descriptors.
        unsafe { libc::close(fds[0]) };
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !super::reader_gone(fds[1]) && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(super::reader_gone(fds[1]), "reader closed");
        unsafe { libc::close(fds[1]) };
    }
}

#[cfg(test)]
mod pid_tests {
    use crate::Sys;

    #[test]
    fn this_process_is_alive_and_a_reaped_child_is_not() {
        let s = super::PlatformSys;
        assert_eq!(s.pid_alive(std::process::id()), Some(true));
        let mut c = std::process::Command::new("true").spawn().unwrap();
        let pid = c.id();
        c.wait().unwrap();
        assert_eq!(s.pid_alive(pid), Some(false));
        assert_eq!(s.pid_alive(0), None);
        // pid 1 belongs to another user: EPERM still means alive
        assert_eq!(s.pid_alive(1), Some(true));
    }
}

#[cfg(test)]
mod account_tests {
    use crate::sys;

    #[test]
    fn ids_users_groups_and_mounts_agree_with_the_system() {
        let s = sys();
        let ids = s.process_ids().unwrap();
        assert_eq!(Some(ids.euid), crate::euid());
        let root = s.passwd_by_uid(0).expect("uid 0 is known");
        assert_eq!(root.name, "root");
        assert_eq!(s.passwd_by_name("root").map(|p| p.uid), Some(0));
        assert_eq!(
            s.user_name(ids.uid),
            s.passwd_by_uid(ids.uid).map(|p| p.name)
        );
        let g = s.group_by_gid(0).expect("gid 0 is known");
        assert_eq!(s.group_by_name(&g.name).map(|g| g.gid), Some(0));
        if let Some(me) = s.passwd_by_uid(ids.uid) {
            let gl = s.user_groups(&me.name, me.gid).unwrap();
            assert_eq!(gl.first(), Some(&me.gid));
        }
        assert!(s.passwd_by_name("no-such-user-gvnix").is_none());
        if cfg!(target_os = "linux") {
            let m = s.mounts().unwrap();
            assert!(m.iter().any(|e| e.target == b"/"));
        }
    }
}

// ---- directory descriptors (api-0.53) ---------------------------------------------------

/// An open directory: every name is resolved relative to it, and a name is never followed
/// when it is a symbolic link (`O_NOFOLLOW`, `AT_SYMLINK_NOFOLLOW`). A walk that holds one of
/// these per level cannot be redirected by a directory that is swapped for a link while it
/// runs, and it reaches entries deeper than `PATH_MAX` (GNU's `fts` with `FTS_CWDFD`).
#[derive(Debug)]
pub struct DirFd(std::os::fd::OwnedFd);

const DIR_OPEN: libc::c_int = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC;

fn owned(fd: libc::c_int) -> io::Result<std::os::fd::OwnedFd> {
    use std::os::fd::FromRawFd;
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `fd` was just returned by the kernel and nothing else owns it.
    Ok(unsafe { std::os::fd::OwnedFd::from_raw_fd(fd) })
}

/// A validated single name, NUL-terminated: on the stack when it fits (every name a file
/// system allows does, `NAME_MAX` 255), so a stat by name allocates nothing (api-0.75; a
/// heap `CString` per call was 4 % of `find`'s instructions).
struct Name {
    stack: [u8; 256],
    len: usize,
    heap: Option<CString>,
}

impl Name {
    fn as_cstr(&self) -> &CStr {
        match &self.heap {
            Some(c) => c,
            None => CStr::from_bytes_with_nul(&self.stack[..=self.len]).unwrap_or_default(),
        }
    }

    fn as_ptr(&self) -> *const libc::c_char {
        self.as_cstr().as_ptr()
    }
}

/// A single component: not empty, no `/`, not `.` or `..`, no NUL (`EINVAL` otherwise).
fn one_name(name: &std::ffi::OsStr) -> io::Result<Name> {
    let b = name.as_bytes();
    if b.is_empty() || b == b"." || b == b".." || b.contains(&b'/') || b.contains(&0) {
        return Err(io::Error::from_raw_os_error(libc::EINVAL));
    }
    let mut n = Name {
        stack: [0; 256],
        len: b.len(),
        heap: None,
    };
    if b.len() < n.stack.len() {
        n.stack[..b.len()].copy_from_slice(b);
    } else {
        n.heap = Some(CString::new(b).map_err(|_| io::Error::from_raw_os_error(libc::EINVAL))?);
    }
    Ok(n)
}

fn meta_stat(st: &libc::stat) -> FileMeta {
    let kind = match st.st_mode & libc::S_IFMT {
        libc::S_IFLNK => FileKind::Symlink,
        libc::S_IFDIR => FileKind::Dir,
        libc::S_IFREG => FileKind::File,
        libc::S_IFIFO => FileKind::Fifo,
        libc::S_IFSOCK => FileKind::Socket,
        libc::S_IFBLK => FileKind::Block,
        libc::S_IFCHR => FileKind::Char,
        _ => FileKind::Other,
    };
    #[allow(clippy::unnecessary_cast)]
    FileMeta {
        kind,
        size: st.st_size as u64,
        mode: Some(st.st_mode as u32),
        uid: Some(st.st_uid),
        gid: Some(st.st_gid),
        nlink: Some(st.st_nlink as u64),
        inode: Some(st.st_ino as u64),
        dev: Some(st.st_dev as u64),
        atime: Some(ns(st.st_atime as i64, st.st_atime_nsec as i64)),
        mtime: Some(ns(st.st_mtime as i64, st.st_mtime_nsec as i64)),
        ctime: Some(ns(st.st_ctime as i64, st.st_ctime_nsec as i64)),
        btime: None,
        blocks: Some(st.st_blocks as u64),
        rdev: Some(st.st_rdev as u64),
        blksize: Some(st.st_blksize as u64),
    }
}

/// `statx` for a descriptor stat, so a [`FileMeta`] taken through a handle has the birth
/// time a path stat has (`std::fs::Metadata::created` uses `statx` too). `None` when the
/// call is not there — `ENOSYS` on an old kernel, `EPERM` under a seccomp filter that
/// predates it (older container runtimes) — and the caller falls back to `fstatat`; the
/// answer is remembered, so a refused `statx` costs one call per process, not per stat.
/// `btime` is set only when the file system reported it (`STATX_BTIME` in `stx_mask`).
#[cfg(all(target_os = "linux", any(target_env = "gnu", target_env = "musl")))]
fn statx_meta(
    dirfd: RawFd,
    name: &std::ffi::CStr,
    flags: libc::c_int,
) -> Option<io::Result<FileMeta>> {
    use std::sync::atomic::{AtomicBool, Ordering};
    static UNAVAILABLE: AtomicBool = AtomicBool::new(false);
    if UNAVAILABLE.load(Ordering::Relaxed) {
        return None;
    }
    let mut sx = std::mem::MaybeUninit::<libc::statx>::uninit();
    // SAFETY: `dirfd` is open, `name` is NUL-terminated (empty only with AT_EMPTY_PATH),
    // and `sx` is a valid out-pointer.
    // The raw system call, as `std` makes it: in the static release build (`+crt-static`)
    // glibc's `statx` wrapper resolved to NULL and the first handle stat crashed.
    let r = unsafe {
        libc::syscall(
            libc::SYS_statx,
            dirfd,
            name.as_ptr(),
            flags | libc::AT_STATX_SYNC_AS_STAT,
            libc::STATX_BASIC_STATS | libc::STATX_BTIME,
            sx.as_mut_ptr(),
        )
    };
    if r != 0 {
        let e = io::Error::last_os_error();
        return match e.raw_os_error() {
            Some(libc::ENOSYS) | Some(libc::EPERM) => {
                UNAVAILABLE.store(true, Ordering::Relaxed);
                None
            }
            _ => Some(Err(e)),
        };
    }
    // SAFETY: statx returned 0, so `sx` is initialized.
    let sx = unsafe { sx.assume_init() };
    Some(Ok(meta_statx(&sx)))
}

#[cfg(all(target_os = "linux", any(target_env = "gnu", target_env = "musl")))]
fn meta_statx(sx: &libc::statx) -> FileMeta {
    let t = |ts: &libc::statx_timestamp| ns(ts.tv_sec, i64::from(ts.tv_nsec));
    let mode = libc::mode_t::from(sx.stx_mode);
    let kind = match mode & libc::S_IFMT {
        libc::S_IFLNK => FileKind::Symlink,
        libc::S_IFDIR => FileKind::Dir,
        libc::S_IFREG => FileKind::File,
        libc::S_IFIFO => FileKind::Fifo,
        libc::S_IFSOCK => FileKind::Socket,
        libc::S_IFBLK => FileKind::Block,
        libc::S_IFCHR => FileKind::Char,
        _ => FileKind::Other,
    };
    #[allow(clippy::unnecessary_cast)]
    FileMeta {
        kind,
        size: sx.stx_size,
        mode: Some(mode as u32),
        uid: Some(sx.stx_uid),
        gid: Some(sx.stx_gid),
        nlink: Some(u64::from(sx.stx_nlink)),
        inode: Some(sx.stx_ino),
        // packed as `st_dev`/`st_rdev` are, so both stats agree (`dev_major`/`dev_minor`)
        dev: Some(libc::makedev(sx.stx_dev_major, sx.stx_dev_minor) as u64),
        atime: Some(t(&sx.stx_atime)),
        mtime: Some(t(&sx.stx_mtime)),
        ctime: Some(t(&sx.stx_ctime)),
        btime: (sx.stx_mask & libc::STATX_BTIME != 0).then(|| t(&sx.stx_btime)),
        blocks: Some(sx.stx_blocks),
        rdev: Some(libc::makedev(sx.stx_rdev_major, sx.stx_rdev_minor) as u64),
        blksize: Some(u64::from(sx.stx_blksize)),
    }
}

/// Opens directory `p`. With `follow == false` a symbolic link as its last component is
/// refused (`ELOOP`/`ENOTDIR`); earlier components are resolved as usual.
/// The soft `RLIMIT_NOFILE`, or `None` when it is unlimited or cannot be read.
pub fn open_files_limit() -> Option<u64> {
    let mut r = std::mem::MaybeUninit::<libc::rlimit>::uninit();
    // SAFETY: `r` is a valid out-pointer for getrlimit.
    if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, r.as_mut_ptr()) } != 0 {
        return None;
    }
    // SAFETY: getrlimit returned 0, so `r` is initialized.
    let r = unsafe { r.assume_init() };
    #[allow(clippy::unnecessary_cast)] // `rlim_t` is not `u64` on every Unix
    (r.rlim_cur != libc::RLIM_INFINITY).then_some(r.rlim_cur as u64)
}

/// See [`crate::physical_memory`].
pub fn physical_memory() -> Option<u64> {
    // SAFETY: sysconf has no memory-safety preconditions.
    let (pages, size) = unsafe {
        (
            libc::sysconf(libc::_SC_PHYS_PAGES),
            libc::sysconf(libc::_SC_PAGESIZE),
        )
    };
    let (pages, size) = (u64::try_from(pages).ok()?, u64::try_from(size).ok()?);
    pages.checked_mul(size).filter(|&n| n > 0)
}

/// See [`crate::cpu_counts`].
pub fn cpu_counts() -> (usize, usize) {
    let fallback = || std::thread::available_parallelism().map_or(1, |n| n.get());
    // SAFETY: sysconf has no memory-safety preconditions.
    let conf = unsafe { libc::sysconf(libc::_SC_NPROCESSORS_CONF) };
    let configured = usize::try_from(conf).ok().filter(|&n| n > 0);
    #[cfg(any(target_os = "linux", target_os = "android"))]
    let available = {
        let mut set = std::mem::MaybeUninit::<libc::cpu_set_t>::zeroed();
        // SAFETY: `set` is a valid, zeroed cpu_set_t of the size passed.
        let r = unsafe {
            libc::sched_getaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), set.as_mut_ptr())
        };
        // SAFETY: sched_getaffinity succeeded, so `set` is initialized.
        (r == 0)
            .then(|| unsafe { libc::CPU_COUNT(&set.assume_init()) })
            .and_then(|n| usize::try_from(n).ok())
            .filter(|&n| n > 0)
    };
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    let available = {
        // SAFETY: sysconf has no memory-safety preconditions.
        let n = unsafe { libc::sysconf(libc::_SC_NPROCESSORS_ONLN) };
        usize::try_from(n).ok().filter(|&n| n > 0)
    };
    let available = available.unwrap_or_else(fallback);
    (available, configured.unwrap_or(available))
}

pub fn quota_exceeded() -> io::Error {
    io::Error::from_raw_os_error(libc::EDQUOT)
}

pub fn limit_file_size(bytes: u64) -> io::Result<()> {
    let mut r = std::mem::MaybeUninit::<libc::rlimit>::uninit();
    // SAFETY: `r` is a valid out-pointer for getrlimit.
    if unsafe { libc::getrlimit(libc::RLIMIT_FSIZE, r.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: getrlimit returned 0, so `r` is initialized.
    let mut r = unsafe { r.assume_init() };
    #[allow(clippy::unnecessary_cast)] // `rlim_t` is not `u64` on every Unix
    let want = bytes as libc::rlim_t;
    // never above the hard limit (an unprivileged process cannot raise it)
    r.rlim_cur = if r.rlim_max == libc::RLIM_INFINITY {
        want
    } else {
        want.min(r.rlim_max)
    };
    // SAFETY: SIG_IGN for SIGXFSZ has no handler to run; then setrlimit with a valid struct.
    unsafe {
        libc::signal(libc::SIGXFSZ, libc::SIG_IGN);
        if libc::setrlimit(libc::RLIMIT_FSIZE, &r) != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

pub fn open_dir(p: &Path, follow: bool) -> io::Result<DirFd> {
    let c = cpath(p)?;
    let flags = DIR_OPEN | if follow { 0 } else { libc::O_NOFOLLOW };
    // SAFETY: `c` is a valid NUL-terminated path.
    Ok(DirFd(owned(unsafe { libc::open(c.as_ptr(), flags) })?))
}

/// As [`DIR_OPEN`], for a directory only entered, never listed: needs no read permission on
/// it, as `chdir` needs none (`O_PATH`, or `O_SEARCH` where that exists).
#[cfg(any(target_os = "linux", target_os = "android"))]
const DIR_ENTER: libc::c_int = libc::O_PATH | libc::O_DIRECTORY | libc::O_CLOEXEC;
#[cfg(target_os = "macos")]
const DIR_ENTER: libc::c_int = 0x4000_0000 | libc::O_DIRECTORY | libc::O_CLOEXEC; // O_SEARCH
#[cfg(not(any(target_os = "linux", target_os = "android", target_os = "macos")))]
const DIR_ENTER: libc::c_int = DIR_OPEN;

/// [`open_dir`] without the right to list it (api-0.151).
pub fn enter_dir(p: &Path, follow: bool) -> io::Result<DirFd> {
    let c = cpath(p)?;
    let flags = DIR_ENTER | if follow { 0 } else { libc::O_NOFOLLOW };
    // SAFETY: `c` is a valid NUL-terminated path.
    Ok(DirFd(owned(unsafe { libc::open(c.as_ptr(), flags) })?))
}

/// One entry of a directory held for changes to its owner, mode and times (api-0.153):
/// whatever has its name by the time they are made, they land on what was held. On Linux an
/// `O_PATH` descriptor, which needs no permission on the entry and opens no device or FIFO;
/// elsewhere the name, compared with the recorded `(dev, inode)` before each change.
#[derive(Debug)]
pub struct Pin {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    fd: std::os::fd::OwnedFd,
    /// The directory the name is in; `None`: the name is a path.
    dir: Option<DirFd>,
    name: std::ffi::CString,
    /// A link at the name was followed when it was held.
    follow: bool,
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    id: Option<(u64, u64)>,
}

/// Holds the entry at `p` for changes; `follow`: what a link there leads to.
pub fn pin(p: &Path, follow: bool) -> io::Result<Pin> {
    let c = cpath(p)?;
    // SAFETY: `cpath` is NUL-terminated, and lives as long as this borrow.
    Pin::new(
        None,
        unsafe { std::ffi::CStr::from_ptr(c.as_ptr()) }.into(),
        follow,
    )
}

impl Pin {
    fn new(dir: Option<DirFd>, name: std::ffi::CString, follow: bool) -> io::Result<Pin> {
        #[cfg(any(target_os = "linux", target_os = "android"))]
        {
            let at = dir.as_ref().map_or(libc::AT_FDCWD, DirFd::raw);
            let nofollow = if follow { 0 } else { libc::O_NOFOLLOW };
            let flags = libc::O_PATH | nofollow | libc::O_CLOEXEC;
            // SAFETY: `at` is open or `AT_FDCWD`, `name` NUL-terminated.
            let fd = owned(unsafe { libc::openat(at, name.as_ptr(), flags) })?;
            Ok(Pin {
                fd,
                dir,
                name,
                follow,
            })
        }
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        {
            let mut p = Pin {
                dir,
                name,
                follow,
                id: None,
            };
            p.id = p.named()?.identity();
            Ok(p)
        }
    }

    fn at(&self) -> RawFd {
        self.dir.as_ref().map_or(libc::AT_FDCWD, DirFd::raw)
    }

    fn nofollow(&self) -> libc::c_int {
        if self.follow {
            0
        } else {
            libc::AT_SYMLINK_NOFOLLOW
        }
    }

    /// What has the name now.
    fn named(&self) -> io::Result<FileMeta> {
        let mut st = std::mem::MaybeUninit::<libc::stat>::uninit();
        // SAFETY: the directory is open, the name NUL-terminated, `st` a valid out-pointer.
        check(unsafe {
            libc::fstatat(
                self.at(),
                self.name.as_ptr(),
                st.as_mut_ptr(),
                self.nofollow(),
            )
        })?;
        // SAFETY: fstatat returned 0, so `st` is initialized.
        Ok(meta_stat(&unsafe { st.assume_init() }))
    }

    /// The name, if it still means the entry held: where no call takes the entry itself.
    fn still_named(&self) -> io::Result<()> {
        #[cfg(any(target_os = "linux", target_os = "android"))]
        let id = self.stat()?.identity();
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        let id = self.id;
        if self.named()?.identity() != id {
            return Err(io::Error::from_raw_os_error(libc::ENOENT));
        }
        Ok(())
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    fn raw(&self) -> RawFd {
        use std::os::fd::AsRawFd;
        self.fd.as_raw_fd()
    }

    /// The entry by its descriptor's name in `/proc`, for kernels without the direct call.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    fn proc_name(&self) -> io::Result<std::ffi::CString> {
        Ok(std::ffi::CString::new(format!(
            "/proc/self/fd/{}",
            self.raw()
        ))?)
    }

    pub fn stat(&self) -> io::Result<FileMeta> {
        #[cfg(any(target_os = "linux", target_os = "android"))]
        {
            #[cfg(all(target_os = "linux", any(target_env = "gnu", target_env = "musl")))]
            if let Some(r) = statx_meta(self.raw(), c"", libc::AT_EMPTY_PATH) {
                return r;
            }
            let mut st = std::mem::MaybeUninit::<libc::stat>::uninit();
            // SAFETY: the descriptor is open and `st` is a valid out-pointer.
            check(unsafe { libc::fstat(self.raw(), st.as_mut_ptr()) })?;
            // SAFETY: fstat returned 0, so `st` is initialized.
            Ok(meta_stat(&unsafe { st.assume_init() }))
        }
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        {
            self.still_named()?;
            self.named()
        }
    }

    pub fn set_owner(&self, uid: Option<u32>, gid: Option<u32>) -> io::Result<()> {
        let u = uid.map_or(libc::uid_t::MAX, |u| u as libc::uid_t);
        let g = gid.map_or(libc::gid_t::MAX, |g| g as libc::gid_t);
        #[cfg(any(target_os = "linux", target_os = "android"))]
        // SAFETY: the descriptor is open; the empty name is the entry itself.
        return check(unsafe {
            libc::fchownat(self.raw(), c"".as_ptr(), u, g, libc::AT_EMPTY_PATH)
        });
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        {
            self.still_named()?;
            let f = libc::AT_SYMLINK_NOFOLLOW;
            // SAFETY: the directory is open, the name NUL-terminated.
            check(unsafe { libc::fchownat(self.at(), self.name.as_ptr(), u, g, f) })
        }
    }

    pub fn set_times(&self, atime: crate::SetTime, mtime: crate::SetTime) -> io::Result<()> {
        let ts = [timespec(atime), timespec(mtime)];
        #[cfg(any(target_os = "linux", target_os = "android"))]
        {
            // SAFETY: the descriptor is open, `ts` two timespecs.
            let r = check(unsafe {
                libc::utimensat(self.raw(), c"".as_ptr(), ts.as_ptr(), libc::AT_EMPTY_PATH)
            });
            // before Linux 5.8
            match r {
                Err(e) if e.raw_os_error() == Some(libc::EINVAL) => {}
                r => return r,
            }
            let p = self.proc_name()?;
            // SAFETY: `p` is NUL-terminated, `ts` two timespecs.
            match check(unsafe { libc::utimensat(libc::AT_FDCWD, p.as_ptr(), ts.as_ptr(), 0) }) {
                Err(e) if e.raw_os_error() == Some(libc::ENOENT) => {} // no /proc here
                r => return r,
            }
        }
        self.still_named()?;
        let f = libc::AT_SYMLINK_NOFOLLOW;
        // SAFETY: the directory is open, the name NUL-terminated, `ts` two timespecs.
        check(unsafe { libc::utimensat(self.at(), self.name.as_ptr(), ts.as_ptr(), f) })
    }

    /// The permission bits; a symbolic link has none to set (`EOPNOTSUPP`).
    pub fn set_mode(&self, mode: u32) -> io::Result<()> {
        #[cfg(any(target_os = "linux", target_os = "android"))]
        {
            if self.stat()?.kind == FileKind::Symlink {
                return Err(io::Error::from_raw_os_error(libc::EOPNOTSUPP));
            }
            let p = self.proc_name()?;
            // SAFETY: `p` is NUL-terminated.
            match check(unsafe { libc::chmod(p.as_ptr(), mode as libc::mode_t) }) {
                Err(e) if e.raw_os_error() == Some(libc::ENOENT) => {} // no /proc here
                r => return r,
            }
        }
        self.still_named()?;
        chmod_nofollow(self.at(), &self.name, mode)
    }

    /// Gives what is held the further name `to`, in the open directory `dir` or (`None`) at
    /// that path (api-0.154).
    pub fn link(&self, dir: Option<&DirFd>, to: &Path) -> io::Result<()> {
        #[cfg(any(target_os = "linux", target_os = "android"))]
        {
            use std::os::unix::ffi::OsStrExt;
            let p = self.proc_name()?;
            // following this name leads to what is held, a link itself included
            let p = Path::new(std::ffi::OsStr::from_bytes(p.as_bytes()));
            match link(None, p, dir, to, true) {
                Err(e) if e.raw_os_error() == Some(libc::ENOENT) => {} // no /proc here
                r => return r,
            }
        }
        self.still_named()?;
        let flags = if self.follow {
            libc::AT_SYMLINK_FOLLOW
        } else {
            0
        };
        let t = cpath(to)?;
        let at = dir.map_or(libc::AT_FDCWD, DirFd::raw);
        // SAFETY: the descriptors are open or `AT_FDCWD`, the names NUL-terminated.
        check(unsafe { libc::linkat(self.at(), self.name.as_ptr(), at, t.as_ptr(), flags) })
    }

    /// Sets an extended attribute, never through a link (api-0.154). `ENOTSUP` where the
    /// entry cannot be reached for it (no `/proc`).
    pub fn set_xattr(&self, name: &[u8], value: &[u8]) -> io::Result<()> {
        #[cfg(any(target_os = "linux", target_os = "android"))]
        {
            use std::os::unix::ffi::OsStrExt;
            let p = self.proc_name()?;
            let p = Path::new(std::ffi::OsStr::from_bytes(p.as_bytes()));
            match set_xattr(p, name, value, true) {
                Err(e) if e.raw_os_error() == Some(libc::ENOENT) => {
                    Err(io::Error::from_raw_os_error(libc::ENOTSUP))
                }
                r => r,
            }
        }
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        {
            let flags = libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC;
            // SAFETY: the directory is open, the name NUL-terminated.
            let fd = owned(unsafe { libc::openat(self.at(), self.name.as_ptr(), flags) })?;
            let d = DirFd(fd);
            if d.stat()?.identity() != self.id {
                return Err(io::Error::from_raw_os_error(libc::ENOENT));
            }
            d.set_xattr(name, value)
        }
    }

    /// Whether files made here belong to who made them, are dated by this system's clock and
    /// keep their inode numbers: [`local_fs`].
    pub fn is_local(&self) -> bool {
        #[cfg(target_os = "linux")]
        return local_fs(self.raw());
        #[cfg(not(target_os = "linux"))]
        false
    }

    /// Whether the entry, a directory made just now, got a default ACL from its parent: then
    /// the umask took no part in its mode. Also when that cannot be found out.
    pub fn has_default_acl(&self) -> bool {
        #[cfg(target_os = "linux")]
        {
            let Ok(p) = self.proc_name() else {
                return true;
            };
            let name = c"system.posix_acl_default";
            // SAFETY: both strings are NUL-terminated; no value is asked for, only its size.
            let r = unsafe { libc::getxattr(p.as_ptr(), name.as_ptr(), std::ptr::null_mut(), 0) };
            let e = io::Error::last_os_error().raw_os_error();
            r >= 0 || !matches!(e, Some(libc::ENODATA | libc::ENOTSUP))
        }
        #[cfg(not(target_os = "linux"))]
        false
    }
}

/// Not network and FUSE file systems and those of other systems: they may give a file another
/// owner, another clock's birth time, or a new inode number later. A file system that is not
/// in the list counts as local; away from Linux none does.
#[cfg(target_os = "linux")]
fn local_fs(fd: RawFd) -> bool {
    const FOREIGN: [u64; 24] = [
        0x4d44,      // msdos, vfat
        0x2011_bab0, // exfat
        0x5346_544e, // ntfs
        0x7366_746e, // ntfs3
        0x4244,      // hfs
        0x482b,      // hfs+
        0x4858,      // hfsx
        0x6969,      // nfs
        0x517b,      // smb
        0xff53_4d42, // cifs
        0xfe53_4d42, // smb2
        0x6573_5546, // fuse
        0x0102_1997, // 9p
        0x5346_414f, // afs
        0x6b41_4653, // kafs
        0x7375_7245, // coda
        0x00c3_6400, // ceph
        0x0bd0_0bd0, // lustre
        0x7461_636f, // ocfs2
        0x0116_1970, // gfs2
        0x4750_4653, // gpfs
        0x1983_0326, // beegfs
        0xbacb_acbc, // vmhgfs
        0x786f_4256, // vboxsf
    ];
    let mut st = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: the descriptor is open and `st` is a valid out-pointer.
    if unsafe { libc::fstatfs(fd, st.as_mut_ptr()) } != 0 {
        return false;
    }
    // SAFETY: fstatfs returned 0, so `st` is initialized.
    let t = unsafe { st.assume_init() }.f_type as u64 & 0xffff_ffff;
    !FOREIGN.contains(&t)
}

/// The clock files are dated by, ns since the epoch (api-0.153): never later than the birth
/// time of a file made after the call on a local file system. `None` where it is not known.
pub fn file_clock() -> Option<i64> {
    #[cfg(target_os = "linux")]
    {
        let mut ts = std::mem::MaybeUninit::<libc::timespec>::uninit();
        // The kernel is asked directly where its struct is `timespec`: a preloaded library may
        // show the program another time (`faketime`), and the file system does not see that one.
        #[cfg(target_pointer_width = "64")]
        // SAFETY: `ts` is a valid out-pointer.
        let r = unsafe {
            libc::syscall(
                libc::SYS_clock_gettime,
                libc::CLOCK_REALTIME_COARSE,
                ts.as_mut_ptr(),
            )
        };
        #[cfg(not(target_pointer_width = "64"))]
        // SAFETY: `ts` is a valid out-pointer.
        let r = unsafe { libc::clock_gettime(libc::CLOCK_REALTIME_COARSE, ts.as_mut_ptr()) };
        if r != 0 {
            return None;
        }
        // SAFETY: clock_gettime returned 0, so `ts` is initialized.
        let ts = unsafe { ts.assume_init() };
        #[allow(clippy::unnecessary_cast)]
        Some(ts.tv_sec as i64 * 1_000_000_000 + ts.tv_nsec as i64)
    }
    #[cfg(not(target_os = "linux"))]
    None
}

/// `renameat` of the path `from` to the entry `to` of an open directory (api-0.153).
pub fn rename_into(from: &Path, dir: &DirFd, to: &std::ffi::OsStr) -> io::Result<()> {
    let (f, t) = (cpath(from)?, one_name(to)?);
    // SAFETY: the descriptor is open, `f` and `t` are NUL-terminated.
    check(unsafe { libc::renameat(libc::AT_FDCWD, f.as_ptr(), dir.raw(), t.as_ptr()) })
}

/// `linkat`: the entry `from`, in the open directory `dir` or (`None`) at that path, gets the
/// further name `to` in the same way (api-0.154). `follow`: a link at `from` is followed,
/// otherwise it gets the name itself.
pub fn link(
    dir: Option<&DirFd>,
    from: &Path,
    to_dir: Option<&DirFd>,
    to: &Path,
    follow: bool,
) -> io::Result<()> {
    let name = |d: Option<&DirFd>, p: &Path| {
        if d.is_some() {
            one_name(p.as_os_str())?; // refuses all but a single name
        }
        cpath(p)
    };
    let (f, t) = (name(dir, from)?, name(to_dir, to)?);
    let raw = |d: Option<&DirFd>| d.map_or(libc::AT_FDCWD, DirFd::raw);
    let flags = if follow { libc::AT_SYMLINK_FOLLOW } else { 0 };
    // SAFETY: the descriptors are open or `AT_FDCWD`, `f` and `t` are NUL-terminated.
    check(unsafe { libc::linkat(raw(dir), f.as_ptr(), raw(to_dir), t.as_ptr(), flags) })
}

impl DirFd {
    /// Holds the directory itself for changes, also one only entered (api-0.154).
    pub fn pin(&self) -> io::Result<Pin> {
        Ok(Pin {
            #[cfg(any(target_os = "linux", target_os = "android"))]
            fd: self.0.try_clone()?,
            #[cfg(not(any(target_os = "linux", target_os = "android")))]
            id: self.stat()?.identity(),
            dir: Some(self.try_clone()?),
            name: c".".into(),
            follow: false,
        })
    }

    /// [`Pin::is_local`] for a directory.
    pub fn is_local(&self) -> bool {
        #[cfg(target_os = "linux")]
        return local_fs(self.raw());
        #[cfg(not(target_os = "linux"))]
        false
    }

    /// Holds an entry for changes: [`Pin`]. `follow`: what a link there leads to.
    pub fn pin_at(&self, name: &std::ffi::OsStr, follow: bool) -> io::Result<Pin> {
        let c = one_name(name)?;
        // SAFETY: `one_name` is NUL-terminated, and lives as long as this borrow.
        let c = unsafe { std::ffi::CStr::from_ptr(c.as_ptr()) };
        Pin::new(Some(self.try_clone()?), c.into(), follow)
    }

    /// `fchown` of the directory itself (api-0.153). Not on one only entered.
    pub fn set_owner(&self, uid: Option<u32>, gid: Option<u32>) -> io::Result<()> {
        std::os::unix::fs::fchown(&self.0, uid, gid)
    }

    /// `fchmod` of the directory itself (api-0.153).
    pub fn set_mode(&self, mode: u32) -> io::Result<()> {
        // SAFETY: the descriptor is open.
        check(unsafe { libc::fchmod(self.raw(), mode as libc::mode_t) })
    }

    /// `futimens` of the directory itself (api-0.153).
    pub fn set_times(&self, atime: crate::SetTime, mtime: crate::SetTime) -> io::Result<()> {
        let ts = [timespec(atime), timespec(mtime)];
        // SAFETY: the descriptor is open and `ts` points to two timespecs.
        check(unsafe { libc::futimens(self.raw(), ts.as_ptr()) })
    }

    fn raw(&self) -> RawFd {
        use std::os::fd::AsRawFd;
        self.0.as_raw_fd()
    }

    /// `fstat` of the directory itself (`statx` with an empty name on Linux, so the birth
    /// time comes too).
    pub fn stat(&self) -> io::Result<FileMeta> {
        #[cfg(all(target_os = "linux", any(target_env = "gnu", target_env = "musl")))]
        if let Some(r) = statx_meta(self.raw(), c"", libc::AT_EMPTY_PATH) {
            return r;
        }
        let mut st = std::mem::MaybeUninit::<libc::stat>::uninit();
        // SAFETY: the descriptor is open and `st` is a valid out-pointer.
        check(unsafe { libc::fstat(self.raw(), st.as_mut_ptr()) })?;
        // SAFETY: fstat returned 0, so `st` is initialized.
        let st = unsafe { st.assume_init() };
        Ok(meta_stat(&st))
    }

    /// `fstatat` of an entry; `follow == false` is `AT_SYMLINK_NOFOLLOW`.
    pub fn stat_at(&self, name: &std::ffi::OsStr, follow: bool) -> io::Result<FileMeta> {
        let c = one_name(name)?;
        let flags = if follow { 0 } else { libc::AT_SYMLINK_NOFOLLOW };
        #[cfg(all(target_os = "linux", any(target_env = "gnu", target_env = "musl")))]
        if let Some(r) = statx_meta(self.raw(), c.as_cstr(), flags) {
            return r;
        }
        let mut st = std::mem::MaybeUninit::<libc::stat>::uninit();
        // SAFETY: descriptor open, `c` a valid single name, `st` a valid out-pointer.
        check(unsafe { libc::fstatat(self.raw(), c.as_ptr(), st.as_mut_ptr(), flags) })?;
        // SAFETY: fstatat returned 0, so `st` is initialized.
        let st = unsafe { st.assume_init() };
        Ok(meta_stat(&st))
    }

    /// Makes `c`'s child start in this directory (api-0.74): a close-on-exec duplicate of
    /// the descriptor is `fchdir`ed in the child before `exec`, as GNU `find -execdir`
    /// does. No path is resolved, so a directory renamed or swapped since it was opened
    /// cannot redirect the command.
    pub fn set_child_cwd(&self, c: &mut std::process::Command) -> io::Result<()> {
        use std::os::fd::AsRawFd;
        use std::os::unix::process::CommandExt;
        // SAFETY: the descriptor is open; F_DUPFD_CLOEXEC returns a new one or -1.
        let fd = owned(unsafe { libc::fcntl(self.raw(), libc::F_DUPFD_CLOEXEC, 0) })?;
        // SAFETY: the closure runs in the child between fork and exec, and only calls
        // `fchdir`, which is async-signal-safe; `fd` lives as long as the Command.
        unsafe {
            c.pre_exec(move || {
                if libc::fchdir(fd.as_raw_fd()) != 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        Ok(())
    }

    /// `readlinkat`: the target of the symbolic link `name` (api-0.73). Any length.
    pub fn read_link_at(&self, name: &std::ffi::OsStr) -> io::Result<std::ffi::OsString> {
        let c = one_name(name)?;
        let mut buf = vec![0u8; 256];
        loop {
            // SAFETY: descriptor open, `c` a valid single name, `buf` writable for its length.
            let n = unsafe {
                libc::readlinkat(self.raw(), c.as_ptr(), buf.as_mut_ptr().cast(), buf.len())
            };
            if n < 0 {
                return Err(io::Error::last_os_error());
            }
            let n = n as usize;
            if n < buf.len() {
                buf.truncate(n);
                return Ok(<std::ffi::OsString as std::os::unix::ffi::OsStringExt>::from_vec(buf));
            }
            // possibly cut: try again with more room
            let more = buf.len() * 2;
            buf.resize(more, 0);
        }
    }

    /// `openat(O_DIRECTORY | O_NOFOLLOW)` of an entry: a link is never entered.
    pub fn open_dir_at(&self, name: &std::ffi::OsStr) -> io::Result<DirFd> {
        let c = one_name(name)?;
        // SAFETY: descriptor open, `c` a valid single name.
        let fd = unsafe { libc::openat(self.raw(), c.as_ptr(), DIR_OPEN | libc::O_NOFOLLOW) };
        Ok(DirFd(owned(fd)?))
    }

    /// `openat(fd, "..", O_DIRECTORY | O_NOFOLLOW)`: the directory this one is in now
    /// (api-0.66). A caller that wants *the* parent it came from compares the result's
    /// `(dev, inode)` with the one it recorded, as `fts` does when it climbs back.
    pub fn open_parent(&self) -> io::Result<DirFd> {
        // SAFETY: descriptor open, the name a valid NUL-terminated literal.
        let fd = unsafe { libc::openat(self.raw(), c"..".as_ptr(), DIR_OPEN | libc::O_NOFOLLOW) };
        Ok(DirFd(owned(fd)?))
    }

    /// The same to work in, not to list (api-0.156), as [`DirFd::enter_dir_at`].
    pub fn enter_parent(&self) -> io::Result<DirFd> {
        // SAFETY: descriptor open, the name a valid NUL-terminated literal.
        let fd = unsafe { libc::openat(self.raw(), c"..".as_ptr(), DIR_ENTER) };
        Ok(DirFd(owned(fd)?))
    }

    /// `openat(O_DIRECTORY)` of an entry, following a symbolic link (api-0.56; `fts`'s
    /// `FTS_LOGICAL` and `FTS_COMFOLLOW`). The name is resolved relative to the held
    /// descriptor, so only a link that is this entry is followed, never a swapped parent.
    pub fn open_dir_at_following(&self, name: &std::ffi::OsStr) -> io::Result<DirFd> {
        let c = one_name(name)?;
        // SAFETY: descriptor open, `c` a valid single name.
        let fd = unsafe { libc::openat(self.raw(), c.as_ptr(), DIR_OPEN) };
        Ok(DirFd(owned(fd)?))
    }

    /// `fchownat`; `None` leaves that id alone (`-1`), and `follow == false` is
    /// `AT_SYMLINK_NOFOLLOW`, which changes a link itself (api-0.56).
    pub fn set_owner_at(
        &self,
        name: &std::ffi::OsStr,
        uid: Option<u32>,
        gid: Option<u32>,
        follow: bool,
    ) -> io::Result<()> {
        let c = one_name(name)?;
        let u = uid.map_or(libc::uid_t::MAX, |u| u as libc::uid_t);
        let g = gid.map_or(libc::gid_t::MAX, |g| g as libc::gid_t);
        let flags = if follow { 0 } else { libc::AT_SYMLINK_NOFOLLOW };
        // SAFETY: descriptor open, `c` a valid single name; -1 (MAX) leaves an id alone.
        check(unsafe { libc::fchownat(self.raw(), c.as_ptr(), u, g, flags) })
    }

    /// `mkdirat`; `mode` before the umask.
    pub fn mkdir_at(&self, name: &std::ffi::OsStr, mode: u32) -> io::Result<()> {
        let c = one_name(name)?;
        // SAFETY: descriptor open, `c` a valid single name.
        check(unsafe { libc::mkdirat(self.raw(), c.as_ptr(), mode as libc::mode_t) })
    }

    /// `faccessat(fd, name, mode, AT_EACCESS)`: the effective ids, as GNU rm's
    /// `write_protected_non_symlink` asks (api-0.87).
    pub fn access_at(&self, name: &std::ffi::OsStr, a: crate::Access) -> io::Result<()> {
        let c = one_name(name)?;
        let m = match a {
            crate::Access::Read => libc::R_OK,
            crate::Access::Write => libc::W_OK,
            crate::Access::Exec => libc::X_OK,
        };
        // SAFETY: descriptor open, `c` a valid single name.
        check(unsafe { libc::faccessat(self.raw(), c.as_ptr(), m, libc::AT_EACCESS) })
    }

    /// `unlinkat`, with `AT_REMOVEDIR` for a directory.
    pub fn unlink_at(&self, name: &std::ffi::OsStr, dir: bool) -> io::Result<()> {
        let c = one_name(name)?;
        let flags = if dir { libc::AT_REMOVEDIR } else { 0 };
        // SAFETY: descriptor open, `c` a valid single name.
        check(unsafe { libc::unlinkat(self.raw(), c.as_ptr(), flags) })
    }

    /// [`DirFd::open_dir_at`] without the right to list it (api-0.151).
    pub fn enter_dir_at(&self, name: &std::ffi::OsStr, follow: bool) -> io::Result<DirFd> {
        let c = one_name(name)?;
        let flags = DIR_ENTER | if follow { 0 } else { libc::O_NOFOLLOW };
        // SAFETY: descriptor open, `c` a valid single name.
        Ok(DirFd(owned(unsafe {
            libc::openat(self.raw(), c.as_ptr(), flags)
        })?))
    }

    /// The directory's own extended attributes (api-0.152).
    pub fn xattrs(&self) -> io::Result<Vec<(Vec<u8>, Vec<u8>)>> {
        fd_xattrs(self.raw())
    }

    /// Sets one of them (api-0.152).
    pub fn set_xattr(&self, name: &[u8], value: &[u8]) -> io::Result<()> {
        set_fd_xattr(self.raw(), name, value)
    }

    /// Another descriptor of the same directory (api-0.151): for a call that needs two
    /// directories ([`DirFd::rename_to`]) without holding both of the caller's.
    pub fn try_clone(&self) -> io::Result<DirFd> {
        Ok(DirFd(self.0.try_clone()?))
    }

    /// `openat(O_RDONLY)` of an entry (api-0.151); `follow == false` adds `O_NOFOLLOW`.
    pub fn open_read_at(&self, name: &std::ffi::OsStr, follow: bool) -> io::Result<File> {
        let flags = libc::O_RDONLY | if follow { 0 } else { libc::O_NOFOLLOW };
        self.open_at(name, flags, 0)
    }

    /// [`DirFd::open_read_at`] that does not wait for a FIFO's writer (api-0.172).
    pub fn open_read_ready_at(&self, name: &std::ffi::OsStr, follow: bool) -> io::Result<File> {
        let nofollow = if follow { 0 } else { libc::O_NOFOLLOW };
        self.open_at(name, libc::O_RDONLY | libc::O_NONBLOCK | nofollow, 0)
    }

    /// `openat(O_WRONLY)` of an entry (api-0.151). `exclusive` creates it and refuses any
    /// entry that is there, a link included; `follow == false` adds `O_NOFOLLOW`.
    pub fn open_write_at(
        &self,
        name: &std::ffi::OsStr,
        o: crate::OpenAt,
        follow: bool,
    ) -> io::Result<File> {
        let mut flags = libc::O_WRONLY;
        for (on, f) in [
            (o.create || o.exclusive, libc::O_CREAT),
            (o.exclusive, libc::O_EXCL),
            (o.truncate && !o.append, libc::O_TRUNC),
            (o.append, libc::O_APPEND),
            (!follow, libc::O_NOFOLLOW),
        ] {
            if on {
                flags |= f;
            }
        }
        self.open_at(name, flags, o.mode)
    }

    fn open_at(&self, name: &std::ffi::OsStr, flags: libc::c_int, mode: u32) -> io::Result<File> {
        let c = one_name(name)?;
        loop {
            // SAFETY: descriptor open, `c` a valid single name; the mode is read only with
            // O_CREAT, and is passed as the int a variadic call promotes it to.
            let r = owned(unsafe {
                libc::openat(
                    self.raw(),
                    c.as_ptr(),
                    flags | libc::O_CLOEXEC,
                    mode as libc::c_uint,
                )
            });
            match r {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                r => return Ok(File::from(r?)),
            }
        }
    }

    /// `renameat` of the entry `from` to `to` in the directory `dir` (api-0.151). Neither
    /// name is followed when it is a link.
    pub fn rename_to(
        &self,
        from: &std::ffi::OsStr,
        dir: &DirFd,
        to: &std::ffi::OsStr,
    ) -> io::Result<()> {
        let (f, t) = (one_name(from)?, one_name(to)?);
        // SAFETY: both descriptors are open, `f` and `t` valid single names.
        check(unsafe { libc::renameat(self.raw(), f.as_ptr(), dir.raw(), t.as_ptr()) })
    }

    /// `linkat` of the entry `from` as `to` in the directory `dir` (api-0.151). A link at
    /// `from` gets the new name itself; it is not followed.
    pub fn link_to(
        &self,
        from: &std::ffi::OsStr,
        dir: &DirFd,
        to: &std::ffi::OsStr,
    ) -> io::Result<()> {
        let (f, t) = (one_name(from)?, one_name(to)?);
        // SAFETY: both descriptors are open, `f` and `t` valid single names.
        check(unsafe { libc::linkat(self.raw(), f.as_ptr(), dir.raw(), t.as_ptr(), 0) })
    }

    /// `symlinkat` (api-0.151): `target` is stored as given.
    pub fn symlink_at(
        &self,
        target: &Path,
        name: &std::ffi::OsStr,
        _kind: LinkKind,
    ) -> io::Result<()> {
        let (t, c) = (cpath(target)?, one_name(name)?);
        // SAFETY: descriptor open, `t` and `c` valid NUL-terminated strings.
        check(unsafe { libc::symlinkat(t.as_ptr(), self.raw(), c.as_ptr()) })
    }

    /// `mknodat` (api-0.151); `mode` before the umask.
    pub fn mknod_at(
        &self,
        name: &std::ffi::OsStr,
        kind: crate::FileKind,
        mode: u32,
        rdev: u64,
    ) -> io::Result<()> {
        let t = node_type(kind)?;
        let c = one_name(name)?;
        let m = mode as libc::mode_t & 0o7777;
        #[cfg(not(target_os = "macos"))]
        // SAFETY: descriptor open, `c` a valid single name.
        return check(unsafe { libc::mknodat(self.raw(), c.as_ptr(), t | m, rdev as libc::dev_t) });
        // macOS has it since version 13: looked up, so that the program starts on older ones.
        #[cfg(target_os = "macos")]
        {
            type Mknodat = unsafe extern "C" fn(
                libc::c_int,
                *const libc::c_char,
                libc::mode_t,
                libc::dev_t,
            ) -> libc::c_int;
            // SAFETY: the name is NUL-terminated.
            let f = unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"mknodat".as_ptr()) };
            if f.is_null() {
                return Err(io::Error::from_raw_os_error(libc::ENOSYS));
            }
            // SAFETY: the system's `mknodat` has this type.
            let f = unsafe { std::mem::transmute::<*mut libc::c_void, Mknodat>(f) };
            // SAFETY: descriptor open, `c` a valid single name.
            check(unsafe { f(self.raw(), c.as_ptr(), t | m, rdev as libc::dev_t) })
        }
    }

    /// `utimensat` (api-0.151); `follow == false` changes a link itself.
    pub fn set_times_at(
        &self,
        name: &std::ffi::OsStr,
        atime: crate::SetTime,
        mtime: crate::SetTime,
        follow: bool,
    ) -> io::Result<()> {
        let ts = [timespec(atime), timespec(mtime)];
        let c = one_name(name)?;
        let flags = if follow { 0 } else { libc::AT_SYMLINK_NOFOLLOW };
        // SAFETY: descriptor open, `c` a valid single name, `ts` two timespecs.
        check(unsafe { libc::utimensat(self.raw(), c.as_ptr(), ts.as_ptr(), flags) })
    }

    /// Sets an entry's permission bits (setuid, setgid and sticky included), never through
    /// a symbolic link: [`chmod_nofollow`].
    pub fn set_mode_at(&self, name: &std::ffi::OsStr, mode: u32) -> io::Result<()> {
        let c = one_name(name)?;
        // SAFETY: `one_name` is NUL-terminated, and lives as long as this borrow.
        let c = unsafe { std::ffi::CStr::from_ptr(c.as_ptr()) };
        chmod_nofollow(self.raw(), c, mode)
    }

    /// The entries, without `.` and `..`, in `readdir` order. They are read through a
    /// duplicate of the held descriptor, rewound first, so every call starts at the first
    /// entry. Like GNU's `fts`, this needs only read permission on the directory, not
    /// search permission: re-opening `.` would need search (api-0.55, chmod's
    /// CONTRACT_REQUEST §3). A read error after some entries comes back with the entries
    /// read so far.
    pub fn entries(&self) -> (Vec<crate::RawDirEntry>, Option<io::Error>) {
        self.listing(false)
    }

    /// [`DirFd::entries`] with `.` and `..` where `readdir` returns them (api-0.73: `ls
    /// -f` lists the directory in that exact order).
    pub fn entries_with_dots(&self) -> (Vec<crate::RawDirEntry>, Option<io::Error>) {
        self.listing(true)
    }

    /// Linux: `getdents64` on the handle's own descriptor, rewound first. No duplicate is
    /// opened, so every descriptor the listing could show (`ls -l /proc/self/fd`) is still
    /// open when the caller stats it, as with GNU's `DIR` (api-0.73).
    #[cfg(target_os = "linux")]
    fn listing(&self, keep_dots: bool) -> (Vec<crate::RawDirEntry>, Option<io::Error>) {
        use std::os::unix::ffi::OsStringExt;
        let fd = self.raw();
        // SAFETY: the descriptor is open; nothing else reads it (the handle owns it).
        if unsafe { libc::lseek(fd, 0, libc::SEEK_SET) } < 0 {
            return (Vec::new(), Some(io::Error::last_os_error()));
        }
        let mut v = Vec::new();
        let mut buf = vec![0u8; 64 << 10];
        loop {
            // SAFETY: `buf` is writable for its length; the kernel fills whole records.
            let n = unsafe { libc::syscall(libc::SYS_getdents64, fd, buf.as_mut_ptr(), buf.len()) };
            if n < 0 {
                return (v, Some(io::Error::last_os_error()));
            }
            if n == 0 {
                return (v, None);
            }
            let mut at = 0usize;
            let n = n as usize;
            // struct linux_dirent64 { u64 d_ino; i64 d_off; u16 d_reclen; u8 d_type; char d_name[]; }
            while at + 19 <= n {
                let ino = u64::from_ne_bytes(buf[at..at + 8].try_into().unwrap_or([0; 8]));
                let reclen = usize::from(u16::from_ne_bytes([buf[at + 16], buf[at + 17]]));
                if reclen == 0 || at + reclen > n {
                    break;
                }
                let dtype = buf[at + 18];
                let name_bytes = &buf[at + 19..at + reclen];
                let len = name_bytes
                    .iter()
                    .position(|&b| b == 0)
                    .unwrap_or(name_bytes.len());
                let name = &name_bytes[..len];
                at += reclen;
                if !keep_dots && (name == b"." || name == b"..") {
                    continue;
                }
                let kind = match dtype {
                    libc::DT_DIR => Some(FileKind::Dir),
                    libc::DT_REG => Some(FileKind::File),
                    libc::DT_LNK => Some(FileKind::Symlink),
                    libc::DT_FIFO => Some(FileKind::Fifo),
                    libc::DT_SOCK => Some(FileKind::Socket),
                    libc::DT_BLK => Some(FileKind::Block),
                    libc::DT_CHR => Some(FileKind::Char),
                    _ => None,
                };
                v.push(crate::RawDirEntry {
                    name: std::ffi::OsString::from_vec(name.to_vec()),
                    kind,
                    inode: Some(ino),
                });
            }
        }
    }

    #[cfg(not(target_os = "linux"))]
    fn listing(&self, keep_dots: bool) -> (Vec<crate::RawDirEntry>, Option<io::Error>) {
        use nix::dir::{Dir, Type};
        use std::os::unix::ffi::OsStringExt;
        // SAFETY: the descriptor is open; F_DUPFD_CLOEXEC returns a new one or -1.
        let fd = unsafe { libc::fcntl(self.raw(), libc::F_DUPFD_CLOEXEC, 0) };
        let fd = owned(fd).and_then(|fd| {
            use std::os::fd::AsRawFd;
            // The duplicate shares the offset with the held descriptor, which nothing
            // else reads: rewind it.
            // SAFETY: `fd` is open.
            if unsafe { libc::lseek(fd.as_raw_fd(), 0, libc::SEEK_SET) } < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(fd)
        });
        let d = match fd.and_then(|fd| Dir::from_fd(fd).map_err(io::Error::from)) {
            Ok(d) => d,
            Err(e) => return (Vec::new(), Some(e)),
        };
        let mut v = Vec::new();
        for e in d {
            match e {
                Ok(e) => {
                    let n = e.file_name().to_bytes();
                    if !keep_dots && (n == b"." || n == b"..") {
                        continue;
                    }
                    v.push(crate::RawDirEntry {
                        name: std::ffi::OsString::from_vec(n.to_vec()),
                        kind: e.file_type().map(|t| match t {
                            Type::Directory => FileKind::Dir,
                            Type::File => FileKind::File,
                            Type::Symlink => FileKind::Symlink,
                            Type::Fifo => FileKind::Fifo,
                            Type::Socket => FileKind::Socket,
                            Type::BlockDevice => FileKind::Block,
                            Type::CharacterDevice => FileKind::Char,
                        }),
                        inode: Some(e.ino()),
                    });
                }
                Err(e) => return (v, Some(io::Error::from(e))),
            }
        }
        (v, None)
    }
}

#[cfg(test)]
mod dirfd_stat_tests {
    use super::*;

    /// A stat through a handle and a stat by path describe the same file the same way,
    /// birth time included (du's CONTRACT_REQUEST §2: `--time=birth` through a walk).
    #[test]
    fn a_handle_stat_equals_the_path_stat_birth_time_included() {
        let d = std::env::temp_dir().join(format!("gvnix-sys-statx-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir(&d).unwrap();
        std::fs::write(d.join("f"), b"hello").unwrap();
        std::os::unix::fs::symlink("f", d.join("l")).unwrap();
        let h = open_dir(&d, false).unwrap();
        let by_path = |p: &Path, follow: bool| {
            let m = if follow {
                std::fs::metadata(p)
            } else {
                std::fs::symlink_metadata(p)
            };
            meta(&m.unwrap())
        };
        let cases = [
            (h.stat().unwrap(), by_path(&d, true)),
            (
                h.stat_at("f".as_ref(), false).unwrap(),
                by_path(&d.join("f"), false),
            ),
            (
                h.stat_at("l".as_ref(), false).unwrap(),
                by_path(&d.join("l"), false),
            ),
            (
                h.stat_at("l".as_ref(), true).unwrap(),
                by_path(&d.join("l"), true),
            ),
        ];
        std::fs::remove_dir_all(&d).unwrap();
        for (i, (a, b)) in cases.iter().enumerate() {
            assert_eq!(a, b, "case {i}");
        }
        // where the path stat has a birth time (ext4, btrfs, tmpfs ≥ 5.x), so does the handle's
        if cases[1].1.btime.is_some() {
            assert!(cases[1].0.btime.is_some());
        }
        assert_eq!(
            h.stat_at("nope".as_ref(), false)
                .unwrap_err()
                .raw_os_error(),
            Some(libc::ENOENT)
        );
    }
}

/// Whether `sig`'s disposition is SIG_IGN right now (read, never changed).
fn ignored_now(sig: libc::c_int) -> bool {
    // SAFETY: sigaction(2) with a null new action only reads the current one into `old`,
    // a zeroed struct this function owns.
    unsafe {
        let mut old: libc::sigaction = std::mem::zeroed();
        libc::sigaction(sig, std::ptr::null(), &mut old) == 0 && old.sa_sigaction == libc::SIG_IGN
    }
}

/// SIGTERM, SIGINT and SIGHUP for a server that has something to end first (`gvnix serve`).
/// Without a handler the kernel drops them for process 1, so a container would not stop. One
/// that was ignored at the start (`nohup`, a script's `&`) stays ignored.
pub struct EndSignals(std::os::unix::net::UnixStream);

impl EndSignals {
    /// From now on these signals wait for [`EndSignals::wait`].
    pub fn catch() -> io::Result<EndSignals> {
        use std::os::fd::AsRawFd as _;
        let (rx, tx) = std::os::unix::net::UnixStream::pair()?;
        // a handler must not block, however many signals come
        tx.set_nonblocking(true)?;
        let fd = tx.as_raw_fd();
        std::mem::forget(tx); // the handlers write to it for the life of the process
        for sig in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            if ignored_now(sig) {
                continue;
            }
            let action = move || {
                let b = [sig as u8];
                // SAFETY: write(2) to a socket this process keeps open; async-signal-safe.
                unsafe { libc::write(fd, b.as_ptr().cast(), 1) };
            };
            // SAFETY: the action only calls write(2), which is async-signal-safe; the registry
            // keeps errno.
            unsafe { signal_hook_registry::register(sig, action) }?;
        }
        Ok(EndSignals(rx))
    }

    /// Waits for the first one.
    pub fn wait(&mut self) -> io::Result<i32> {
        use std::io::Read as _;
        let mut b = [0u8];
        self.0.read_exact(&mut b)?;
        Ok(i32::from(b[0]))
    }
}

/// Ends the process by the signal, as without a handler; process 1, which that does not end,
/// exits with 128 + the signal.
pub fn end_by_signal(sig: i32) -> ! {
    // SAFETY: signal(2) and raise(3) with a signal number; no memory is involved.
    unsafe {
        libc::signal(sig, libc::SIG_DFL);
        libc::raise(sig);
    }
    std::process::exit(128 + sig)
}

/// Held by the shell around each launch (fork + exec): a signal that ends the shell takes
/// it exclusively, so no child starts after the shell has listed its children.
static LAUNCH: std::sync::RwLock<()> = std::sync::RwLock::new(());

pub fn launch_guard() -> std::sync::RwLockReadGuard<'static, ()> {
    LAUNCH.read().unwrap_or_else(|p| p.into_inner())
}

pub fn forward_signals_to_children() -> io::Result<()> {
    use std::io::Read as _;
    use std::os::fd::AsRawFd as _;
    use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
    static SIG: AtomicI32 = AtomicI32::new(0);
    static SENT: AtomicBool = AtomicBool::new(false);
    static WAKE: AtomicI32 = AtomicI32::new(-1);
    let (mut rx, tx) = std::os::unix::net::UnixStream::pair()?;
    WAKE.store(tx.as_raw_fd(), Ordering::SeqCst);
    std::mem::forget(tx); // the handler writes to it for the life of the process
    for sig in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
        // A signal ignored when the shell started stays ignored (POSIX, as bash): a
        // non-interactive bash starts its `&` jobs with SIGINT ignored. Installing a handler
        // over it made the outcome depend on timing: ignored before the handler was in,
        // handled after (2026-12-03, the ~1-in-100 "hang" under a background launch).
        if ignored_now(sig) {
            continue;
        }
        let action = move |info: &libc::siginfo_t| {
            if SIG
                .compare_exchange(0, sig, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
            {
                // kill(2) and friends, not the terminal (`children::imp::sent_by_a_process`)
                SENT.store(
                    crate::children::imp::sent_by_a_process(info),
                    Ordering::SeqCst,
                );
                let b = [1u8];
                // SAFETY: write(2) to a socket this process keeps open; async-signal-safe.
                unsafe { libc::write(WAKE.load(Ordering::SeqCst), b.as_ptr().cast(), 1) };
            }
        };
        // SAFETY: the action only uses atomics and write(2), both async-signal-safe.
        unsafe { signal_hook_registry::register_sigaction(sig, action) }?;
    }
    std::thread::Builder::new()
        .name("gvnix sh signals".into())
        .spawn(move || {
            let mut b = [0u8; 1];
            if rx.read(&mut b).is_ok() {
                let sig = SIG.load(Ordering::SeqCst);
                if SENT.load(Ordering::SeqCst) {
                    // Stop the script where it is, then end its children (2026-12-06, the
                    // brush audit: the shell spent ~300 ms killing children in rounds while
                    // the script went on, so `kill -TERM` let it run to the end; bash dies
                    // at once). No new launch from here on ([`launch_guard`]: a launch in
                    // progress finishes first, so its child is in the list); the children are
                    // listed; a small process is forked that waits until this shell has died
                    // and only then signals them. The shell's main thread waits for its
                    // child, so it can never see that child die and run the next command.
                    let _no_more = LAUNCH.write().unwrap_or_else(|p| p.into_inner());
                    let kids = direct_children();
                    if !kids.is_empty() {
                        // SAFETY: getpid(2) reads this process's id.
                        let me = unsafe { libc::getpid() };
                        // SAFETY: fork(2) in a multi-threaded process: the child below only
                        // calls async-signal-safe functions (getppid, nanosleep, kill, _exit)
                        // and reads `kids`, allocated before the fork.
                        if unsafe { libc::fork() } == 0 {
                            let ms = libc::timespec {
                                tv_sec: 0,
                                tv_nsec: 1_000_000,
                            };
                            // at most ~2 s: the shell is ending by the signal just below
                            for _ in 0..2000 {
                                // SAFETY: getppid(2) reads the parent's id.
                                if unsafe { libc::getppid() } != me {
                                    break;
                                }
                                // SAFETY: nanosleep(2) with a valid timespec and no remainder.
                                unsafe { libc::nanosleep(&ms, std::ptr::null_mut()) };
                            }
                            for &pid in &kids {
                                // SAFETY: kill(2) sends a signal; no memory is involved.
                                unsafe { libc::kill(pid, sig) };
                            }
                            // SAFETY: _exit(2) ends this forked child without running the
                            // parent's atexit handlers or destructors.
                            unsafe { libc::_exit(0) };
                        }
                    }
                    let _ = signal_hook::low_level::emulate_default_handler(sig);
                    // a signal ignored by the default action is not one of ours (INT, TERM,
                    // HUP all end a process): unreachable in practice; keep the lock held
                    std::mem::forget(_no_more);
                    return;
                }
                let _ = signal_hook::low_level::emulate_default_handler(sig);
            }
        })?;
    Ok(())
}

/// This process's children, by the parent field of `/proc/<pid>/stat` (Linux, Android;
/// elsewhere none are found and the signal only ends this process).
#[cfg(any(target_os = "linux", target_os = "android"))]
fn direct_children() -> Vec<libc::pid_t> {
    let me = std::process::id().to_string();
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir("/proc") {
        for e in rd.flatten() {
            let Some(pid) = e
                .file_name()
                .to_str()
                .and_then(|n| n.parse::<libc::pid_t>().ok())
            else {
                continue;
            };
            let Ok(stat) = std::fs::read_to_string(e.path().join("stat")) else {
                continue;
            };
            let mut rest = stat.rsplit(')').next().unwrap_or("").split_whitespace();
            let (state, ppid) = (rest.next(), rest.next());
            // a zombie has ended already: nothing to signal
            if ppid == Some(me.as_str()) && state != Some("Z") {
                out.push(pid);
            }
        }
    }
    out
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn direct_children() -> Vec<libc::pid_t> {
    Vec::new()
}

pub fn set_thread_name(name: &str) {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    if let Ok(c) = std::ffi::CString::new(name) {
        // SAFETY: PR_SET_NAME reads a NUL-terminated string of at most 16 bytes; `name`
        // is at most 15 bytes plus the terminator.
        unsafe { libc::prctl(libc::PR_SET_NAME, c.as_ptr()) };
    }
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    let _ = name;
}

/// glibc's `gethostid` (sysdeps/unix/sysv/linux/gethostid.c): a 4-byte `/etc/hostid` is the
/// id in native byte order; otherwise the host name's IPv4 address `in` (as `s_addr`, network
/// order in memory) gives `(in << 16) | (in >> 16)`; no address gives 0.
pub(crate) fn host_id_from(
    file: Option<Vec<u8>>,
    addr: impl FnOnce() -> Option<std::net::Ipv4Addr>,
) -> io::Result<u32> {
    if let Some(b) = file
        && b.len() >= 4
    {
        return Ok(u32::from_ne_bytes([b[0], b[1], b[2], b[3]]));
    }
    Ok(match addr() {
        Some(a) => {
            let s_addr = u32::from_ne_bytes(a.octets());
            s_addr.rotate_left(16)
        }
        None => 0,
    })
}

/// `/proc/self/loginuid`: decimal, `4294967295` when unset.
pub(crate) fn parse_loginuid(b: &[u8]) -> io::Result<Option<u32>> {
    let t = std::str::from_utf8(b)
        .ok()
        .map(str::trim)
        .and_then(|t| t.parse::<u32>().ok())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "/proc/self/loginuid"))?;
    Ok((t != u32::MAX).then_some(t))
}

#[cfg(test)]
mod api_0_122 {
    use super::*;
    use crate::{Stream, sys};

    #[test]
    fn host_id_as_glibc() {
        // /etc/hostid wins, native order.
        let f = 0x1234_5678u32.to_ne_bytes().to_vec();
        assert_eq!(host_id_from(Some(f), || None).unwrap(), 0x1234_5678);
        // 127.0.1.1 (Debian's /etc/hosts line for the host name): GNU hostid prints 007f0101.
        let a = std::net::Ipv4Addr::new(127, 0, 1, 1);
        assert_eq!(
            format!("{:08x}", host_id_from(None, || Some(a)).unwrap()),
            "007f0101"
        );
        assert_eq!(host_id_from(None, || None).unwrap(), 0);
        assert_eq!(
            host_id_from(Some(vec![1, 2]), || None).unwrap(),
            0,
            "short file ignored"
        );
    }

    #[test]
    fn loginuid() {
        assert_eq!(parse_loginuid(b"1000").unwrap(), Some(1000));
        assert_eq!(parse_loginuid(b"4294967295").unwrap(), None);
        assert!(parse_loginuid(b"x").is_err());
    }

    #[test]
    fn a_pipe_is_not_a_tty() {
        // cargo test's stdin is not a terminal under CI; when it is, the name is /dev/…
        match sys().tty_name(Stream::Stdin).unwrap() {
            None => {}
            Some(n) => assert!(n.starts_with(b"/dev/"), "{n:?}"),
        }
    }
}

#[cfg(test)]
mod api_0_123 {
    use super::*;

    #[test]
    fn makedev_is_the_inverse_of_major_and_minor() {
        for (ma, mi) in [
            (0, 0),
            (1, 3),
            (7, 0),
            (8, 17),
            (259, 65_536),
            (4095, 1_048_575),
        ] {
            let d = makedev(ma, mi).unwrap();
            assert_eq!(
                (dev_major(d), dev_minor(d)),
                (Some(ma), Some(mi)),
                "{ma}:{mi}"
            );
        }
        assert_eq!(makedev(1, 3), Some(0x103));
        assert_eq!(makedev(1 << 32, 0), None);
        assert_eq!(makedev(0, 1 << 32), None);
    }

    #[test]
    fn open_for_sync_files_dirs_and_fifos() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("f");
        std::fs::write(&f, b"x").unwrap();
        let h = open_for_sync(&f).unwrap();
        h.sync_all().unwrap();
        h.sync_data().unwrap();
        sync_file_system(&h).unwrap();
        // a directory opens read-only and syncs
        open_for_sync(d.path()).unwrap().sync_all().unwrap();
        // a FIFO with no writer: the open does not wait; fsync answers EINVAL, as GNU's
        let p = d.path().join("p");
        let c = cpath(&p).unwrap();
        // SAFETY: `c` is a valid NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        let h = open_for_sync(&p).unwrap();
        assert_eq!(h.sync_all().unwrap_err().raw_os_error(), Some(libc::EINVAL));
        // blocking again after the open
        use std::os::fd::AsRawFd;
        let fl = unsafe { libc::fcntl(h.as_raw_fd(), libc::F_GETFL) };
        assert_eq!(fl & libc::O_NONBLOCK, 0);
        // missing: the read-only open's error
        let e = open_for_sync(&d.path().join("nosuch")).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::NotFound);
        sync_all_filesystems();
    }
}

#[cfg(all(test, target_os = "linux"))]
mod chmod_tests {
    use super::*;

    /// Both ways, `fchmodat2` and the one for a kernel or a container without it.
    #[test]
    fn a_mode_is_never_set_through_a_link() {
        let d = std::env::temp_dir().join(format!("gvnix-chmod-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (f, l) = (d.join("f"), d.join("l"));
        std::fs::write(&f, "x").unwrap();
        std::os::unix::fs::symlink(&f, &l).unwrap();
        let mode = || std::fs::metadata(&f).unwrap().permissions().mode() & 0o7777;
        for way in [chmod_nofollow, chmod_nofollow_by_fd] {
            way(libc::AT_FDCWD, &cpath(&f).unwrap(), 0o4711).unwrap();
            assert_eq!(mode(), 0o4711);
            let e = way(libc::AT_FDCWD, &cpath(&l).unwrap(), 0o600).unwrap_err();
            assert_eq!(e.raw_os_error(), Some(libc::EOPNOTSUPP));
            assert_eq!(mode(), 0o4711);
            let e = way(libc::AT_FDCWD, &cpath(&d.join("no")).unwrap(), 0o600).unwrap_err();
            assert_eq!(e.raw_os_error(), Some(libc::ENOENT));
        }
        std::fs::remove_dir_all(&d).unwrap();
    }
}
