//! What Windows answers itself (experimental, 0.1.2): which file it is, the read-only flag as
//! a mode, times, links, and the names of the user and the computer. `unsupported.rs` calls it.
//!
//! Modes: Windows has access lists, not permission bits. A file is shown as 644, or 444 with
//! its read-only flag set, a directory as 755; a program (`.exe`, `.com`, `.bat`, `.cmd`) is
//! executable as well. Setting a mode changes that flag and nothing else, so a mode that
//! takes the right to read from anybody is refused: it would hide nothing.

use crate::{FileKind, FileMeta, LinkKind, Passwd, ProcessIds, SetTime, UtsName};
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs::{File, FileTimes, OpenOptions};
use std::io;
use std::os::windows::ffi::OsStrExt as _;
use std::os::windows::fs::OpenOptionsExt as _;
use std::os::windows::io::AsRawHandle as _;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};
use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, LocalFree, SYSTEMTIME};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
    GetNamedSecurityInfoW, GetSecurityInfo, SE_FILE_OBJECT, SE_KERNEL_OBJECT,
};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, AdjustTokenPrivileges, CreateWellKnownSid,
    DACL_SECURITY_INFORMATION, GetAce, GetSidSubAuthority, GetSidSubAuthorityCount,
    GetTokenInformation, IsWellKnownSid, LookupAccountSidW, LookupPrivilegeValueW,
    OWNER_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
    SE_PRIVILEGE_ENABLED, SECURITY_ATTRIBUTES, SetFileSecurityW, TOKEN_ADJUST_PRIVILEGES,
    TOKEN_INFORMATION_CLASS, TOKEN_PRIMARY_GROUP, TOKEN_PRIVILEGES, TOKEN_QUERY, TOKEN_USER,
    TokenPrimaryGroup, TokenUser, WinBuiltinAdministratorsSid, WinLocalSystemSid,
};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, CreateDirectoryW, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_STANDARD_INFO, FILE_WRITE_ATTRIBUTES, FileStandardInfo,
    GetFileInformationByHandle, GetFileInformationByHandleEx,
};
use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RegGetValueW};
use windows_sys::Win32::System::RemoteDesktop::{
    WTSEnumerateSessionsW, WTSFreeMemory, WTSQuerySessionInformationW, WTSUserName,
};
use windows_sys::Win32::System::SystemInformation::{
    ComputerNameDnsHostname, GetComputerNameExW, OSVERSIONINFOW,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows_sys::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
use windows_sys::Win32::System::WindowsProgramming::GetUserNameW;
use windows_sys::w;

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
pub(crate) fn text(b: &[u16]) -> String {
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

/// The number of a security ID. An account of this computer or its domain is the last number
/// of its ID, the system's own accounts 18 to 20; others are made as Cygwin makes them, so that
/// "window manager 1" is not "font driver 1".
///
/// # Safety
/// `sid` points to a valid security ID.
unsafe fn number(sid: PSID) -> Option<u32> {
    // SAFETY: the caller's; each index is below the count.
    unsafe {
        let n = u32::from(*GetSidSubAuthorityCount(sid));
        let rid = *GetSidSubAuthority(sid, n.checked_sub(1)?);
        let first = *GetSidSubAuthority(sid, 0);
        Some(if n == 1 || first == 21 {
            rid
        } else {
            first.wrapping_mul(0x1000).wrapping_add(rid)
        })
    }
}

/// No such number, where a process's user cannot be read (POSIX's `(uid_t)-1`).
pub(crate) const NO_ID: u32 = u32::MAX;

/// A handle that is closed when it goes.
pub(crate) struct Owned(HANDLE);

impl Owned {
    /// `None` for the null handle of a refused call.
    pub(crate) fn new(h: HANDLE) -> Option<Owned> {
        (!h.is_null()).then_some(Owned(h))
    }
    pub(crate) fn get(&self) -> HANDLE {
        self.0
    }
}

// SAFETY: a handle belongs to the process, not to a thread; the system's calls on it lock.
unsafe impl Send for Owned {}
// SAFETY: as above.
unsafe impl Sync for Owned {}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: an open handle that nobody else closes.
        unsafe { CloseHandle(self.0) };
    }
}

pub(crate) fn last() -> io::Error {
    io::Error::last_os_error()
}

/// UTF-16 with a NUL at its end.
pub(crate) fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

pub(crate) fn token(process: HANDLE) -> io::Result<Owned> {
    let mut h: HANDLE = std::ptr::null_mut();
    // SAFETY: the process's handle is open, and `h` is a place for the token's.
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut h) } == 0 {
        return Err(last());
    }
    Owned::new(h).ok_or_else(last)
}

/// A token's answer: aligned for the structures; an ID is at most 68 bytes. In a box, because
/// the answer points into itself and must stay where it was written.
pub(crate) fn ask(t: &Owned, class: TOKEN_INFORMATION_CLASS) -> io::Result<Box<[u64; 32]>> {
    let mut b = Box::new([0u64; 32]);
    let mut n = 0;
    // SAFETY: the token is open and `b` has the size given.
    let ok = unsafe { GetTokenInformation(t.get(), class, b.as_mut_ptr().cast(), 256, &mut n) };
    if ok == 0 { Err(last()) } else { Ok(b) }
}

/// The names of the users seen so far, by number. `None`: two users have this number, or it has
/// no name, so the number is shown.
static NAMES: Mutex<BTreeMap<u32, (String, Option<String>)>> = Mutex::new(BTreeMap::new());

/// The user a process runs as; the name is kept for [`user_name`].
pub(crate) fn process_user(process: HANDLE) -> Option<u32> {
    let u = ask(&token(process).ok()?, TokenUser).ok()?;
    // SAFETY: the call wrote this structure to `u`, whose ID is in `u` too.
    unsafe { remember((*u.as_ptr().cast::<TOKEN_USER>()).User.Sid) }
}

/// The user a process was started for, by who owns it: for a process whose token is closed to
/// an administrator too, as those of other users and of the services are. `None` when that is
/// the administrators' group, which owns what any of them starts. The handle needs
/// `READ_CONTROL`.
pub(crate) fn process_owner(process: HANDLE) -> Option<u32> {
    let (mut sid, mut all) = (std::ptr::null_mut(), std::ptr::null_mut());
    // SAFETY: the handle is open; `sid` is set to point into `all`, which is ours to free.
    unsafe {
        let r = GetSecurityInfo(
            process,
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut sid,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut all,
        );
        if r != 0 {
            return None;
        }
        let known = !sid.is_null() && IsWellKnownSid(sid, WinBuiltinAdministratorsSid) == 0;
        let id = known.then(|| remember(sid)).flatten();
        LocalFree(all);
        id
    }
}

/// An administrator may look at every process, but only after asking for it. For others nothing
/// changes. It is asked for once, by what lists processes, and gvnix only reads with it.
pub(crate) fn may_look_at_all_processes() {
    static ASKED: std::sync::Once = std::sync::Once::new();
    ASKED.call_once(|| {
        let mut h: HANDLE = std::ptr::null_mut();
        // SAFETY: a structure of numbers, all of which may be 0.
        let mut p: TOKEN_PRIVILEGES = unsafe { std::mem::zeroed() };
        p.PrivilegeCount = 1;
        p.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
        let name = wide("SeDebugPrivilege");
        // SAFETY: this process's own token; the name ends with a NUL; no old state is asked for.
        unsafe {
            let how = TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY;
            if OpenProcessToken(GetCurrentProcess(), how, &mut h) == 0 {
                return;
            }
            let Some(t) = Owned::new(h) else { return };
            let luid = &mut p.Privileges[0].Luid;
            if LookupPrivilegeValueW(std::ptr::null(), name.as_ptr(), luid) != 0 {
                let none = std::ptr::null_mut();
                AdjustTokenPrivileges(t.get(), 0, &p, 0, none, std::ptr::null_mut());
            }
        }
    });
}

/// A user's number; the name is kept for [`user_name`].
///
/// # Safety
/// `sid` points to a valid security ID.
unsafe fn remember(sid: PSID) -> Option<u32> {
    // SAFETY: the caller's.
    let (id, full) = unsafe { (number(sid)?, sid_text(sid)?) };
    let mut names = NAMES.lock().unwrap_or_else(|p| p.into_inner());
    match names.get_mut(&id) {
        Some((known, name)) if *known != full => *name = None,
        Some(_) => {}
        None => {
            // SAFETY: as above.
            let name = unsafe { account(sid) };
            names.insert(id, (full, name));
        }
    }
    Some(id)
}

/// The number of the system's own account, whose name is kept for [`user_name`] as well: an
/// ordinary user may ask no process that runs as it.
pub(crate) fn system_user() -> Option<u32> {
    let mut sid = [0u64; 9];
    let mut n = size_of_val(&sid) as u32;
    let p: PSID = sid.as_mut_ptr().cast();
    // SAFETY: `sid` has the size given, aligned and enough for any security ID; it is valid when
    // the call says so.
    unsafe {
        let ok = CreateWellKnownSid(WinLocalSystemSid, std::ptr::null_mut(), p, &mut n);
        (ok != 0).then(|| remember(p)).flatten()
    }
}

/// `S-1-5-…`.
///
/// # Safety
/// `sid` points to a valid security ID.
unsafe fn sid_text(sid: PSID) -> Option<String> {
    let mut p = std::ptr::null_mut();
    // SAFETY: the caller's; `p` is a place for the text, which ends with a NUL and is ours to
    // free.
    unsafe {
        if ConvertSidToStringSidW(sid, &mut p) == 0 {
            return None;
        }
        let n = (0..).take_while(|i| *p.add(*i) != 0).count();
        let s = text(std::slice::from_raw_parts(p, n));
        LocalFree(p.cast());
        Some(s)
    }
}

/// # Safety
/// `sid` points to a valid security ID.
unsafe fn account(sid: PSID) -> Option<String> {
    let (mut name, mut domain) = ([0u16; 257], [0u16; 257]);
    let (mut n, mut d, mut kind) = (257, 257, 0);
    // SAFETY: the caller's; both texts have the sizes given.
    let ok = unsafe {
        LookupAccountSidW(
            std::ptr::null(),
            sid,
            name.as_mut_ptr(),
            &mut n,
            domain.as_mut_ptr(),
            &mut d,
            &mut kind,
        )
    };
    (ok != 0).then(|| text(&name)).filter(|s| !s.is_empty())
}

/// This process's user, or one that [`process_user`] has seen.
pub fn user_name(uid: u32) -> Option<String> {
    if process_ids().is_ok_and(|i| i.uid == uid) {
        return user();
    }
    let names = NAMES.lock().unwrap_or_else(|p| p.into_inner());
    names.get(&uid)?.1.clone()
}

/// How many people are signed in, at the screen or over the network.
pub fn signed_in() -> io::Result<u64> {
    let (mut p, mut n) = (std::ptr::null_mut(), 0);
    // SAFETY: this computer (null), and places for the list and its length.
    if unsafe { WTSEnumerateSessionsW(std::ptr::null_mut(), 0, 1, &mut p, &mut n) } == 0 {
        return match last() {
            // ERROR_NO_MORE_ITEMS: none that this user may see, as over SSH
            e if e.raw_os_error() == Some(259) => Ok(0),
            e => Err(e),
        };
    }
    let mut users = 0;
    for i in 0..n as usize {
        let (mut name, mut size) = (std::ptr::null_mut(), 0);
        // SAFETY: `i` is below the count of the list; the name ends with a NUL and is freed once.
        unsafe {
            let id = (*p.add(i)).SessionId;
            if WTSQuerySessionInformationW(
                std::ptr::null_mut(),
                id,
                WTSUserName,
                &mut name,
                &mut size,
            ) != 0
            {
                users += u64::from(*name != 0);
                WTSFreeMemory(name.cast());
            }
        }
    }
    // SAFETY: the list of the call above, not used again.
    unsafe { WTSFreeMemory(p.cast()) };
    Ok(users)
}

/// This process's user as `S-1-5-…`.
fn my_sid() -> io::Result<String> {
    // SAFETY: the pseudo-handle of this process.
    let u = ask(&token(unsafe { GetCurrentProcess() })?, TokenUser)?;
    // SAFETY: the call wrote this structure to `u`, whose ID is in `u` too.
    unsafe { sid_text((*u.as_ptr().cast::<TOKEN_USER>()).User.Sid) }.ok_or_else(last)
}

/// An access list for this user and the system only, in Windows's own words. `P`: nothing comes
/// from the folder above; `OICI`: what is made inside gets the same.
fn private_list() -> io::Result<Vec<u16>> {
    let sid = my_sid()?;
    Ok(wide(format!("D:P(A;OICI;FA;;;{sid})(A;OICI;FA;;;SY)")))
}

/// Who owns a file or folder, and who has a right to it.
pub struct Rights {
    /// Another owner than this user, the system or the administrators.
    owner: Option<String>,
    /// The others with such a right, but not the system and the administrators.
    others: Vec<String>,
    /// The command that leaves the rights to this user only.
    fix: String,
}

impl Rights {
    /// What is wrong with it and how to put it right; `None`: it is private.
    pub fn wrong(&self) -> Option<String> {
        match (&self.owner, self.others.as_slice()) {
            (Some(o), _) => Some(format!("it belongs to {o}; make your own")),
            (None, []) => None,
            (None, o) => Some(format!(
                "others have rights to it: {} ({})",
                o.join(", "),
                self.fix
            )),
        }
    }
}

/// Who has a right to what is at `p`: any right to its content, or, with `writers`, one to
/// change it. Denials are not counted, so the answer is never too good.
pub fn who_may(p: &Path, writers: bool) -> io::Result<Rights> {
    /// Rights that tell nothing of the content: its attributes, who has rights, waiting for it.
    const HARMLESS: u32 = 0x0012_0088;
    /// Reading and running, by their single names and by the general ones.
    const READING: u32 = 0xA000_0021;
    const INHERIT_ONLY: u8 = 0x08;
    let harmless = if writers {
        HARMLESS | READING
    } else {
        HARMLESS
    };
    let path = std::path::absolute(p)?;
    let w = wide(&path);
    let me = my_sid()?;
    // the system, the administrators, and two that stand for the owner
    let mine = |s: &str| s == me || ["S-1-5-18", "S-1-5-32-544", "S-1-3-0", "S-1-3-4"].contains(&s);
    let (mut owner, mut list, mut all) = (
        std::ptr::null_mut(),
        std::ptr::null_mut::<ACL>(),
        std::ptr::null_mut(),
    );
    // SAFETY: `w` ends with a NUL; `owner` and `list` are set to point into `all`, ours to free.
    let e = unsafe {
        GetNamedSecurityInfoW(
            w.as_ptr(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            std::ptr::null_mut(),
            &mut list,
            std::ptr::null_mut(),
            &mut all,
        )
    };
    if e != 0 {
        return Err(io::Error::from_raw_os_error(e as i32));
    }
    // SAFETY: a valid ID, checked for null first.
    let named = |sid: PSID| unsafe {
        let id = sid_text(sid).unwrap_or_else(|| "somebody unknown".into());
        let name = account(sid).unwrap_or_else(|| id.clone());
        (id, name)
    };
    let mut a = Rights {
        owner: None,
        others: Vec::new(),
        fix: String::new(),
    };
    let mut remove = String::new();
    if owner.is_null() {
        a.owner = Some("nobody".into());
    } else {
        let (id, name) = named(owner);
        a.owner = (!mine(&id)).then_some(name);
    }
    if list.is_null() {
        // no list at all, as on a disk that keeps none: everybody may do everything
        a.others.push("everybody".into());
    } else {
        // SAFETY: the list is valid while `all` is; each entry is looked at only when the call
        // gave it, and as one with an ID only when its kind has it at that place.
        unsafe {
            for i in 0..u32::from((*list).AceCount) {
                let mut ace = std::ptr::null_mut();
                if GetAce(list, i, &mut ace) == 0 {
                    a.others.push("an entry that cannot be read".into());
                    continue;
                }
                let h = *ace.cast::<ACE_HEADER>();
                if h.AceFlags & INHERIT_ONLY != 0 {
                    continue; // for what is made below it, which is looked at by itself
                }
                match h.AceType {
                    0 => {
                        let one = ace.cast::<ACCESS_ALLOWED_ACE>();
                        let (id, name) = named((&raw mut (*one).SidStart).cast());
                        if (*one).Mask & !harmless != 0 && !mine(&id) && !a.others.contains(&name) {
                            remove.push_str(&format!(" \"*{id}\""));
                            a.others.push(name);
                        }
                    }
                    // kinds that deny
                    1 | 6 | 10 | 12 => {}
                    _ => a
                        .others
                        .push("an entry of a kind that gvnix does not know".into()),
                }
            }
        }
    }
    // SAFETY: from the call above; nothing points into it any more.
    unsafe { LocalFree(all.cast()) };
    let deep = if path.is_dir() { "(OI)(CI)" } else { "" };
    let remove = match remove.as_str() {
        "" => String::new(),
        r => format!(" /remove:g{r}"),
    };
    a.fix = format!(
        "icacls \"{}\" /inheritance:r /grant:r \"*{me}:{deep}F\"{remove}",
        path.display()
    );
    Ok(a)
}

/// Calls `f` with that access list in the form the system takes.
fn with_private_list<T>(f: impl FnOnce(PSECURITY_DESCRIPTOR) -> io::Result<T>) -> io::Result<T> {
    let words = private_list()?;
    let mut d = std::ptr::null_mut();
    // SAFETY: `words` ends with a NUL; `d` is a place for the answer, ours to free.
    let ok = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            words.as_ptr(),
            1,
            &mut d,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(last());
    }
    let r = f(d);
    // SAFETY: from the call above, not used again.
    unsafe { LocalFree(d.cast()) };
    r
}

/// Makes `p` for this user only (0700); `AlreadyExists` when there is something.
pub fn create_private_dir(p: &Path) -> io::Result<()> {
    let w = wide(std::path::absolute(p)?);
    with_private_list(|d| {
        let a = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: d,
            bInheritHandle: 0,
        };
        // SAFETY: `w` ends with a NUL, and `a` and its descriptor live through the call.
        if unsafe { CreateDirectoryW(w.as_ptr(), &a) } == 0 {
            return Err(last());
        }
        Ok(())
    })
}

/// Takes everybody else's rights to the file or folder at `p` (0600).
pub fn make_private(p: &Path) -> io::Result<()> {
    let w = wide(std::path::absolute(p)?);
    with_private_list(|d| {
        let what = DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION;
        // SAFETY: `w` ends with a NUL, and `d` lives through the call.
        if unsafe { SetFileSecurityW(w.as_ptr(), what, d) } == 0 {
            return Err(last());
        }
        Ok(())
    })
}

/// The local time zone as a POSIX `TZ` value (`<-08>8<-07>7,M3.2.0/2,M11.1.0/2`): this year's
/// rule, used for every year. The abbreviations are the offsets, as the zone files write them
/// for a zone without letters; Windows has only long, translated names.
pub fn zone_rule() -> Option<String> {
    // SAFETY: plain numbers and text, for which all zeros is a value.
    let mut z: TIME_ZONE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: `z` is what the call writes to.
    let now = unsafe { GetTimeZoneInformation(&mut z) };
    (now != u32::MAX).then(|| rule_of(&z, now))
}

fn rule_of(z: &TIME_ZONE_INFORMATION, now: u32) -> String {
    // minutes to add to local time: west is positive, as in POSIX
    let zone = |west: i32| {
        let (s, m) = (if west > 0 { '-' } else { '+' }, west.unsigned_abs());
        let (h, m) = (m / 60, m % 60);
        let p = if west < 0 { "-" } else { "" };
        if m == 0 {
            format!("<{s}{h:02}>{p}{h}")
        } else {
            format!("<{s}{h:02}{m:02}>{p}{h}:{m:02}")
        }
    };
    let (std, dst) = (z.Bias + z.StandardBias, z.Bias + z.DaylightBias);
    let (from, to) = (&z.DaylightDate, &z.StandardDate);
    if from.wMonth == 0 || to.wMonth == 0 {
        return zone(std); // no summer time
    }
    if from.wYear != 0 || to.wYear != 0 {
        // dates of one year only, which POSIX cannot say: what holds today
        return zone(if now == 2 { dst } else { std });
    }
    let at = |d: &SYSTEMTIME| {
        let m = if d.wMinute == 0 && d.wSecond == 0 {
            String::new()
        } else {
            format!(":{:02}:{:02}", d.wMinute, d.wSecond)
        };
        format!("M{}.{}.{}/{}{m}", d.wMonth, d.wDay, d.wDayOfWeek, d.wHour)
    };
    format!("{}{},{},{}", zone(std), zone(dst), at(from), at(to))
}

/// The user's and the primary group's numbers, from the process's token.
pub fn process_ids() -> io::Result<ProcessIds> {
    // SAFETY: the pseudo-handle of this process.
    let t = token(unsafe { GetCurrentProcess() })?;
    let none = || io::Error::from(io::ErrorKind::Unsupported);
    let u = ask(&t, TokenUser)?;
    // SAFETY: the call wrote this structure to `u`, whose ID is in `u` too.
    let uid = unsafe { number((*u.as_ptr().cast::<TOKEN_USER>()).User.Sid) };
    let g = ask(&t, TokenPrimaryGroup)?;
    // SAFETY: as above.
    let gid = unsafe { number((*g.as_ptr().cast::<TOKEN_PRIMARY_GROUP>()).PrimaryGroup) };
    let (uid, gid) = (uid.ok_or_else(none)?, gid.ok_or_else(none)?);
    Ok(ProcessIds {
        uid,
        euid: uid,
        gid,
        egid: gid,
        groups: Vec::new(),
    })
}

/// The user who runs this, or one whose process was looked at: other numbers cannot be told
/// apart without their domain. Only this user's home is known.
pub fn passwd_by_uid(uid: u32) -> Option<Passwd> {
    let ids = process_ids().ok()?;
    let me = ids.euid == uid;
    Some(Passwd {
        name: user_name(uid)?,
        uid,
        gid: if me { ids.egid } else { NO_ID },
        gecos: String::new(),
        home: me
            .then(|| std::env::var("USERPROFILE").ok())
            .flatten()
            .unwrap_or_default(),
        shell: String::new(),
    })
}

/// The number of the last update, which `ver` shows after the build.
fn update() -> Option<u32> {
    let (mut n, mut size) = (0u32, 4);
    // SAFETY: both names end with a NUL; `n` has the size given.
    let e = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"),
            w!("UBR"),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut n).cast(),
            &mut size,
        )
    };
    (e == 0).then_some(n)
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
    let update = update().map(|u| format!(".{u}")).unwrap_or_default();
    Ok(UtsName {
        sysname: b"Windows_NT".to_vec(),
        nodename: text(&b).into_bytes(),
        release: format!("{}.{}", v.dwMajorVersion, v.dwMinorVersion).into_bytes(),
        version: format!("Build {}{update}", v.dwBuildNumber).into_bytes(),
        machine: std::env::consts::ARCH.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ErrnoExt as _, errno_name, sys};
    use windows_sys::Win32::Security::Authorization::ConvertSecurityDescriptorToStringSecurityDescriptorW;
    use windows_sys::Win32::Security::GetFileSecurityW;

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

    /// The access list of `p` in Windows's words.
    fn list_of(p: &Path) -> String {
        let w = wide(p);
        let mut d = vec![0u64; 512];
        let (mut n, mut s) = (0, std::ptr::null_mut());
        // SAFETY: `w` ends with a NUL, `d` has the size given and then holds a descriptor; the
        // text ends with a NUL (it is not freed: a test).
        unsafe {
            let p = d.as_mut_ptr().cast();
            let ok = GetFileSecurityW(w.as_ptr(), DACL_SECURITY_INFORMATION, p, 4096, &mut n);
            assert_ne!(ok, 0, "{}", last());
            let ok = ConvertSecurityDescriptorToStringSecurityDescriptorW(
                p,
                1,
                DACL_SECURITY_INFORMATION,
                &mut s,
                std::ptr::null_mut(),
            );
            assert_ne!(ok, 0, "{}", last());
            let n = (0..).take_while(|i| *s.add(*i) != 0).count();
            text(std::slice::from_raw_parts(s, n))
        }
    }

    #[test]
    fn a_private_folder_is_the_users_and_the_systems() {
        let d = Dir::new("private");
        let p = d.0.join("p");
        create_private_dir(&p).unwrap();
        assert_eq!(create_private_dir(&p).unwrap_err().errno(), Some(17));
        let f = p.join("inside");
        std::fs::write(&f, b"x").unwrap();
        let g = d.file("g");
        make_private(&g).unwrap();
        assert_eq!(std::fs::read(&g).unwrap(), b"text");
        for x in [&p, &f, &g] {
            // one entry each for this user and the system, nobody else
            let t = list_of(x);
            assert_eq!(t.matches("(A;").count(), 2, "{t}");
            assert_eq!(t.matches('(').count(), 2, "{t}");
            assert!(t.contains(";FA;;;SY)"), "{t}");
        }
    }

    #[test]
    fn a_zone_is_written_as_posix_does() {
        // SAFETY: plain numbers and text.
        let mut z: TIME_ZONE_INFORMATION = unsafe { std::mem::zeroed() };
        z.Bias = -330;
        assert_eq!(rule_of(&z, 0), "<+0530>-5:30");
        z.Bias = 0;
        assert_eq!(rule_of(&z, 0), "<+00>0");
        z.Bias = 480;
        z.DaylightBias = -60;
        let day = |month, week, hour| SYSTEMTIME {
            wMonth: month,
            wDay: week,
            wHour: hour,
            ..Default::default()
        };
        z.DaylightDate = day(3, 2, 2);
        z.StandardDate = day(11, 1, 2);
        assert_eq!(rule_of(&z, 1), "<-08>8<-07>7,M3.2.0/2,M11.1.0/2");
        z.StandardDate.wYear = 2026;
        assert_eq!(
            (rule_of(&z, 1), rule_of(&z, 2)),
            ("<-08>8".into(), "<-07>7".into())
        );
        assert!(zone_rule().is_some());
    }

    /// The level of the process, as Windows' own program tells it: high or the system's.
    #[test]
    fn an_administrator_is_told_from_an_ordinary_user() {
        let o = std::process::Command::new("whoami").arg("/groups").output();
        let o = String::from_utf8_lossy(&o.unwrap().stdout).into_owned();
        assert!(o.contains("S-1-16-"), "{o}");
        let high = o.contains("S-1-16-12288") || o.contains("S-1-16-16384");
        assert_eq!(crate::elevated(), high, "{o}");
    }

    #[test]
    fn somebody_is_signed_in_or_nobody() {
        assert!(signed_in().unwrap() < 100);
    }

    #[test]
    fn the_user_and_the_computer_have_names() {
        let ids = process_ids().unwrap();
        assert_eq!((ids.uid, ids.gid), (ids.euid, ids.egid));
        assert!(!passwd_by_uid(ids.uid).unwrap().name.is_empty());
        // not the next number: that is the next account, which another test may have met
        assert!(passwd_by_uid(ids.uid ^ 0x4000_0000).is_none());
        assert_eq!(user_name(ids.uid), user());
        assert!(!uname().unwrap().nodename.is_empty());
    }
}
