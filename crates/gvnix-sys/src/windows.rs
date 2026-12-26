//! What Windows answers itself (experimental, 0.1.2): which file it is, the read-only flag as
//! a mode, times, links, and the names of the user and the computer. `unsupported.rs` calls it.
//!
//! Modes: Windows has access lists, not permission bits. A file is shown as 644, or 444 with
//! its read-only flag set, a directory as 755; a program (`.exe`, `.com`, `.bat`, `.cmd`) is
//! executable as well. Setting a mode changes that flag and nothing else, so a mode that
//! takes the right to read from anybody is refused: it would hide nothing.

use crate::{FileKind, FileMeta, LinkKind, Passwd, ProcessIds, SetTime, UtsName};
use std::fs::{File, FileTimes, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt as _;
use std::os::windows::io::AsRawHandle as _;
use std::path::Path;
use std::time::{Duration, SystemTime};
use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::Security::{
    GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, PSID, TOKEN_PRIMARY_GROUP,
    TOKEN_QUERY, TOKEN_USER, TokenPrimaryGroup, TokenUser,
};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_STANDARD_INFO, FILE_WRITE_ATTRIBUTES, FileStandardInfo, GetFileInformationByHandle,
    GetFileInformationByHandleEx,
};
use windows_sys::Win32::System::SystemInformation::{
    ComputerNameDnsHostname, GetComputerNameExW, OSVERSIONINFOW,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows_sys::Win32::System::WindowsProgramming::GetUserNameW;

/// Opens what is at `p`, a directory too; `access` 0 asks for no right but to look at it.
fn open(p: &Path, follow: bool, access: u32) -> io::Result<File> {
    let link = if follow {
        0
    } else {
        FILE_FLAG_OPEN_REPARSE_POINT
    };
    OpenOptions::new()
        .access_mode(access)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | link)
        .open(p)
}

/// Linux's numbers and the Windows errors that say the same. The first Windows number of a row
/// is the one `of_errno` makes.
const ERRNOS: &[(i32, &[i32])] = &[
    (1, &[1314]),          // EPERM: a required privilege is not held
    (2, &[2, 3, 15]),      // ENOENT: file, path, drive
    (5, &[1117]),          // EIO
    (13, &[5]),            // EACCES
    (16, &[32, 33, 170]),  // EBUSY: open in another program, locked, in use
    (17, &[183, 80]),      // EEXIST
    (18, &[17]),           // EXDEV
    (20, &[267]),          // ENOTDIR
    (21, &[336]),          // EISDIR
    (22, &[87, 123, 161]), // EINVAL: also a name that cannot be
    (24, &[4]),            // EMFILE
    (28, &[112, 39]),      // ENOSPC
    (30, &[19]),           // EROFS
    (31, &[1142]),         // EMLINK
    (36, &[206]),          // ENAMETOOLONG
    (39, &[145]),          // ENOTEMPTY
    (40, &[1921]),         // ELOOP
    (95, &[50, 1, 120]),   // EOPNOTSUPP
];

/// Added to a Windows error that has no Linux number, so that nobody takes it for one.
pub const OTHER: i32 = 1_000_000;

pub fn to_errno(code: i32) -> i32 {
    let known = ERRNOS.iter().find(|(_, w)| w.contains(&code));
    known.map_or_else(|| code.saturating_add(OTHER), |(n, _)| *n)
}

pub fn of_errno(n: i32) -> i32 {
    let known = ERRNOS.iter().find(|(e, _)| *e == n);
    match known.and_then(|(_, w)| w.first()) {
        Some(code) => *code,
        None if n >= OTHER => n - OTHER,
        None => n,
    }
}

/// Which file `f` is, how many names it has, and the space it takes.
fn identify(f: &File, m: &mut FileMeta) {
    // SAFETY: plain numbers, for which all zeros is a value.
    let mut i: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: the handle is open for the call, and `i` is what it writes to.
    if unsafe { GetFileInformationByHandle(f.as_raw_handle(), &mut i) } == 0 {
        return;
    }
    let id = u64::from(i.nFileIndexHigh) << 32 | u64::from(i.nFileIndexLow);
    // a file system without IDs answers 0 for every file
    if id != 0 {
        m.inode = Some(id);
        m.dev = Some(u64::from(i.dwVolumeSerialNumber));
    }
    m.nlink = Some(u64::from(i.nNumberOfLinks));
    // SAFETY: as above.
    let mut s: FILE_STANDARD_INFO = unsafe { std::mem::zeroed() };
    // SAFETY: the handle is open for the call, and the size is that of what it writes to.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            f.as_raw_handle(),
            FileStandardInfo,
            (&raw mut s).cast(),
            std::mem::size_of::<FILE_STANDARD_INFO>() as u32,
        )
    };
    if ok != 0 {
        m.blocks = u64::try_from(s.AllocationSize)
            .ok()
            .map(|n| n.div_ceil(512));
    }
}

fn is_program(p: &Path) -> bool {
    let e = p.extension().and_then(|e| e.to_str());
    e.is_some_and(|e| {
        ["exe", "com", "bat", "cmd"]
            .iter()
            .any(|x| e.eq_ignore_ascii_case(x))
    })
}

fn mode_of(m: &std::fs::Metadata, kind: FileKind, p: Option<&Path>) -> Option<u32> {
    let x = if p.is_some_and(is_program) { 0o111 } else { 0 };
    Some(match kind {
        // the flag does not protect a directory: Explorer uses it for something else
        FileKind::Dir => 0o040_755,
        FileKind::Symlink => 0o120_777,
        FileKind::File if m.permissions().readonly() => 0o100_444 | x,
        FileKind::File => 0o100_644 | x,
        _ => return None,
    })
}

pub fn stat(p: &Path, follow: bool) -> io::Result<FileMeta> {
    match open(p, follow, 0) {
        Ok(f) => meta_of(&f, Some(p)),
        // in use, or not ours to open: what the directory says about it
        Err(e) if e.kind() == io::ErrorKind::NotFound => Err(e),
        Err(_) => {
            let m = if follow {
                std::fs::metadata(p)?
            } else {
                std::fs::symlink_metadata(p)?
            };
            let mut out = crate::imp::meta(&m);
            out.mode = mode_of(&m, out.kind, Some(p));
            Ok(out)
        }
    }
}

pub fn meta_of(f: &File, p: Option<&Path>) -> io::Result<FileMeta> {
    let m = f.metadata()?;
    let mut out = crate::imp::meta(&m);
    out.mode = mode_of(&m, out.kind, p);
    identify(f, &mut out);
    Ok(out)
}

/// Whether the read-only flag can say this mode: everybody may read. More rights than the
/// file gets (group, other, execute) are no reason to refuse.
fn read_only(mode: u32) -> io::Result<bool> {
    if mode & 0o444 != 0o444 || mode & 0o7000 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "only the read-only flag can be set on windows, not this mode",
        ));
    }
    Ok(mode & 0o200 == 0)
}

pub fn set_mode(p: &Path, mode: u32, follow: bool) -> io::Result<()> {
    let m = if follow {
        std::fs::metadata(p)?
    } else {
        std::fs::symlink_metadata(p)?
    };
    let ro = read_only(mode)?;
    let mut perm = m.permissions();
    if !m.is_file() || perm.readonly() == ro {
        return Ok(());
    }
    perm.set_readonly(ro);
    std::fs::set_permissions(p, perm)
}

pub fn set_file_mode(f: &File, mode: u32) -> io::Result<()> {
    let ro = read_only(mode)?;
    let mut perm = f.metadata()?.permissions();
    if perm.readonly() == ro {
        return Ok(());
    }
    perm.set_readonly(ro);
    f.set_permissions(perm)
}

/// As `rename(2)` when both names are one file already: nothing to do, and both stay. Some
/// systems say that the target exists.
pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::rename(from, to).or_else(|e| {
        let id = |p| stat(p, false).ok().and_then(|m| Some((m.dev?, m.inode?)));
        match (id(from), id(to)) {
            (Some(a), Some(b)) if a == b => Ok(()),
            _ => Err(e),
        }
    })
}

/// `None`: leave it.
fn instant(t: SetTime) -> io::Result<Option<SystemTime>> {
    let far = || io::Error::new(io::ErrorKind::InvalidInput, "time out of range");
    Ok(match t {
        SetTime::Keep => None,
        SetTime::Now => Some(SystemTime::now()),
        SetTime::At { secs, nanos } => {
            let whole = Duration::from_secs(secs.unsigned_abs());
            let t = if secs < 0 {
                SystemTime::UNIX_EPOCH.checked_sub(whole)
            } else {
                SystemTime::UNIX_EPOCH.checked_add(whole)
            };
            let t = t.and_then(|t| t.checked_add(Duration::from_nanos(u64::from(nanos))));
            Some(t.ok_or_else(far)?)
        }
    })
}

pub fn set_file_times(f: &File, a: SetTime, m: SetTime) -> io::Result<()> {
    let mut t = FileTimes::new();
    if let Some(a) = instant(a)? {
        t = t.set_accessed(a);
    }
    if let Some(m) = instant(m)? {
        t = t.set_modified(m);
    }
    f.set_times(t)
}

pub fn set_times(p: &Path, a: SetTime, m: SetTime, follow: bool) -> io::Result<()> {
    set_file_times(&open(p, follow, FILE_WRITE_ATTRIBUTES)?, a, m)
}

/// Needs Developer Mode or an administrator, as every link on Windows.
pub fn symlink(target: &Path, link: &Path, kind: LinkKind) -> io::Result<()> {
    match kind {
        LinkKind::Dir => std::os::windows::fs::symlink_dir(target, link),
        LinkKind::File => std::os::windows::fs::symlink_file(target, link),
    }
}

/// The text a call wrote as UTF-16, up to its NUL.
fn text(b: &[u16]) -> String {
    let n = b.iter().position(|c| *c == 0).unwrap_or(b.len());
    String::from_utf16_lossy(b.get(..n).unwrap_or(b)) // lint: allow(lossy) names of the system
}

fn user() -> Option<String> {
    let mut b = [0u16; 257];
    let mut n = 257;
    // SAFETY: `b` has the `n` units the call may write.
    let ok = unsafe { GetUserNameW(b.as_mut_ptr(), &mut n) };
    (ok != 0).then(|| text(&b)).filter(|s| !s.is_empty())
}

/// The last number of a security ID, which names the account within its computer or domain.
///
/// # Safety
/// `sid` points to a valid security ID.
unsafe fn last_number(sid: PSID) -> Option<u32> {
    // SAFETY: the caller's; the index is below the count.
    unsafe {
        let n = (*GetSidSubAuthorityCount(sid)).checked_sub(1)?;
        Some(*GetSidSubAuthority(sid, u32::from(n)))
    }
}

/// The user's and the primary group's numbers, from the process's token.
pub fn process_ids() -> io::Result<ProcessIds> {
    struct Token(HANDLE);
    impl Drop for Token {
        fn drop(&mut self) {
            // SAFETY: opened below, closed once.
            unsafe { CloseHandle(self.0) };
        }
    }
    let mut h: HANDLE = std::ptr::null_mut();
    // SAFETY: the pseudo-handle of this process, and a place for the token's.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut h) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let t = Token(h);
    let ask = |class| {
        let mut b = [0u64; 32]; // aligned for the structures; an ID is at most 68 bytes
        let mut n = 0;
        // SAFETY: the token is open and `b` has the size given.
        let ok = unsafe { GetTokenInformation(t.0, class, b.as_mut_ptr().cast(), 256, &mut n) };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(b)
    };
    let none = || io::Error::from(io::ErrorKind::Unsupported);
    let u = ask(TokenUser)?;
    // SAFETY: the call wrote this structure to `u`, whose ID is in `u` too.
    let uid = unsafe { last_number((*u.as_ptr().cast::<TOKEN_USER>()).User.Sid) };
    let g = ask(TokenPrimaryGroup)?;
    // SAFETY: as above.
    let gid = unsafe { last_number((*g.as_ptr().cast::<TOKEN_PRIMARY_GROUP>()).PrimaryGroup) };
    let (uid, gid) = (uid.ok_or_else(none)?, gid.ok_or_else(none)?);
    Ok(ProcessIds {
        uid,
        euid: uid,
        gid,
        egid: gid,
        groups: Vec::new(),
    })
}

/// Only the user who runs this: other numbers cannot be told apart without their domain.
pub fn passwd_by_uid(uid: u32) -> Option<Passwd> {
    let ids = process_ids().ok()?;
    (ids.euid == uid).then_some(())?;
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    Some(Passwd {
        name: user()?,
        uid,
        gid: ids.egid,
        gecos: String::new(),
        home,
        shell: String::new(),
    })
}

pub fn uname() -> io::Result<UtsName> {
    let mut b = [0u16; 256];
    let mut n = 256;
    // SAFETY: `b` has the `n` units the call may write.
    if unsafe { GetComputerNameExW(ComputerNameDnsHostname, b.as_mut_ptr(), &mut n) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: plain numbers and text, for which all zeros is a value.
    let mut v: OSVERSIONINFOW = unsafe { std::mem::zeroed() };
    v.dwOSVersionInfoSize = u32::try_from(size_of::<OSVERSIONINFOW>()).unwrap_or(0);
    // SAFETY: `v` says its size and is what the call writes to; it does not fail.
    unsafe { RtlGetVersion(&mut v) };
    Ok(UtsName {
        sysname: b"Windows_NT".to_vec(),
        nodename: text(&b).into_bytes(),
        release: format!("{}.{}", v.dwMajorVersion, v.dwMinorVersion).into_bytes(),
        version: format!("Build {}", v.dwBuildNumber).into_bytes(),
        machine: std::env::consts::ARCH.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ErrnoExt as _, errno_name, sys};

    struct Dir(std::path::PathBuf);
    impl Dir {
        fn new(name: &str) -> Dir {
            let d = std::env::temp_dir().join(format!("gvnix-win-{}-{name}", std::process::id()));
            std::fs::create_dir_all(&d).unwrap();
            Dir(d)
        }
        fn file(&self, name: &str) -> std::path::PathBuf {
            let p = self.0.join(name);
            std::fs::write(&p, b"text").unwrap();
            p
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn errors_have_linux_numbers_both_ways() {
        for (n, w) in ERRNOS {
            assert_eq!(io::Error::from_errno(*n).errno(), Some(*n));
            for code in *w {
                assert_eq!(to_errno(*code), *n);
            }
        }
        // one without a Linux number comes back as it was, and is not taken for another
        assert_eq!(of_errno(to_errno(21)), 21);
        assert!(to_errno(21) > OTHER);
        let d = Dir::new("errno");
        let f = d.file("f");
        let no = |r: io::Result<()>| r.unwrap_err().errno();
        assert_eq!(no(std::fs::create_dir(&d.0)), Some(17));
        assert_eq!(no(std::fs::remove_dir(&d.0)), Some(39));
        assert_eq!(no(std::fs::remove_file(d.0.join("no"))), Some(2));
        assert_eq!(no(std::fs::remove_file(d.0.join("no/no"))), Some(2));
        assert_eq!(no(std::fs::hard_link(&f, &f)), Some(17));
        assert_eq!(errno_name(&io::Error::from_errno(17)), Some("EEXIST"));
        let e = io::Error::from_errno(21);
        assert_eq!(errno_name(&e), Some("EISDIR"));
        assert_eq!(crate::error_text(&e), "Is a directory");
    }

    #[test]
    fn a_file_is_told_from_another_by_its_id() {
        let d = Dir::new("id");
        let (a, b) = (d.file("a"), d.file("b"));
        let c = d.0.join("c");
        std::fs::hard_link(&a, &c).unwrap();
        let id = |p: &Path| {
            let m = sys().metadata(p, false).unwrap();
            assert!(m.inode.is_some() && m.dev.is_some());
            (m.dev, m.inode, m.nlink)
        };
        assert_eq!(id(&a), id(&c));
        assert_eq!(id(&a).2, Some(2));
        assert_ne!(id(&a).1, id(&b).1);
        assert_ne!(id(&d.0).1, id(&a).1);
        let m = sys().file_metadata(&File::open(&a).unwrap()).unwrap();
        assert_eq!((m.dev, m.inode, m.nlink), id(&a));
        assert!(m.blocks.is_some());
    }

    #[test]
    fn a_rename_onto_another_name_of_the_file_succeeds() {
        let d = Dir::new("rename");
        let (a, b) = (d.file("a"), d.0.join("b"));
        std::fs::hard_link(&a, &b).unwrap();
        crate::rename(&a, &b).unwrap();
        assert!(b.exists());
        let c = d.file("c");
        crate::rename(&c, &b).unwrap();
        assert!(b.exists() && !c.exists());
        assert_eq!(crate::rename(&c, &b).unwrap_err().errno(), Some(2));
    }

    #[test]
    fn a_mode_is_the_read_only_flag() {
        let d = Dir::new("mode");
        let f = d.file("f");
        let mode = |p: &Path| sys().metadata(p, true).unwrap().mode.unwrap() & 0o7777;
        assert_eq!((mode(&f), mode(&d.0)), (0o644, 0o755));
        assert_eq!(mode(&d.file("p.EXE")), 0o755);
        assert!(sys().access(&f, crate::Access::Write).is_ok());
        set_mode(&f, 0o555, true).unwrap();
        assert_eq!(mode(&f), 0o444);
        assert!(sys().access(&f, crate::Access::Write).is_err());
        set_mode(&f, 0o664, true).unwrap();
        assert_eq!(mode(&f), 0o644);
        // these would promise what the flag cannot keep
        for m in [0, 0o600, 0o700, 0o640, 0o4755, 0o1777] {
            let e = set_mode(&f, m, true).unwrap_err();
            assert_eq!(e.kind(), io::ErrorKind::Unsupported);
        }
        assert_eq!(mode(&f), 0o644);
    }

    #[test]
    fn times_are_set() {
        let d = Dir::new("times");
        let f = d.file("f");
        let at = |secs| SetTime::At { secs, nanos: 500 };
        set_times(&f, SetTime::Keep, at(-86_400), true).unwrap();
        let m = sys().metadata(&f, true).unwrap();
        assert_eq!(m.mtime, Some(-86_400 * 1_000_000_000 + 500));
        set_times(&d.0, at(1_000), at(2_000), true).unwrap();
        let m = sys().metadata(&d.0, true).unwrap();
        assert_eq!(m.mtime, Some(2_000 * 1_000_000_000 + 500));
        assert!(set_times(&f, SetTime::Keep, at(i64::MAX), true).is_err());
    }

    #[test]
    fn the_user_and_the_computer_have_names() {
        let ids = process_ids().unwrap();
        assert_eq!((ids.uid, ids.gid), (ids.euid, ids.egid));
        assert!(!passwd_by_uid(ids.uid).unwrap().name.is_empty());
        assert!(passwd_by_uid(ids.uid ^ 1).is_none());
        assert!(!uname().unwrap().nodename.is_empty());
    }
}
