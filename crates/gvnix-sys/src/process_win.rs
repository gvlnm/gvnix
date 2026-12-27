//! Windows processes (desktop preview, 0.2). `NtQuerySystemInformation` lists every process with
//! its times and sizes, another user's too, without a right to open it. The user, the program's
//! path and the command line need the process opened; where Windows refuses, they are missing.
//!
//! Times are in Windows's 100 ns units since boot ([`TICKS`] per second). Process 0, "System
//! Idle Process", is left out: its CPU time is the time nothing ran.
//! What Windows does not have (process group, terminal, state, nice, …) is `platforms = UNIX` in
//! the row's schema. Signals, threads and sockets are not there yet.

use super::*;
use crate::windows::{NO_ID, Owned, last};
use std::ffi::c_void;
use std::os::windows::ffi::OsStringExt as _;
use windows_sys::Wdk::System::SystemInformation::{
    NtQuerySystemInformation, SystemProcessInformation,
};
use windows_sys::Wdk::System::Threading::{
    NtQueryInformationProcess, ProcessCommandLineInformation,
};
use windows_sys::Win32::Foundation::{HANDLE, LocalFree, UNICODE_STRING};
use windows_sys::Win32::Storage::FileSystem::READ_CONTROL;
use windows_sys::Win32::System::SystemInformation::{
    GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_ACCESS_RIGHTS, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::Shell::CommandLineToArgvW;

const TICKS: u64 = 10_000_000;
/// 1601-01-01 to 1970-01-01, in Windows's units.
const EPOCH: i64 = 116_444_736_000_000_000;
/// "The buffer is too small", from the two `Nt` calls.
const TOO_SMALL: i32 = 0xC000_0004_u32 as i32;
/// Lists grow while they are asked for; this bounds the tries' size.
const MOST: usize = 256 << 20;

pub(super) const SIGNALS: &[(&str, i32)] = &[
    ("HUP", 1),
    ("INT", 2),
    ("QUIT", 3),
    ("ABRT", 6),
    ("KILL", 9),
    ("ALRM", 14),
    ("TERM", 15),
];

/// Nothing is ever pinned here.
pub(crate) enum Pin {}

struct Windows;

/// One process as the list has it (the start of `SYSTEM_PROCESS_INFORMATION`; Microsoft's
/// headers call some of these fields reserved, and they have kept their place since Vista).
#[repr(C)]
#[derive(Clone, Copy)]
struct Entry {
    next: u32,
    threads: u32,
    private_set: i64,
    hard_faults: u32,
    threads_most: u32,
    cycles: u64,
    created: i64,
    user: i64,
    kernel: i64,
    name: UNICODE_STRING,
    priority: i32,
    pid: usize,
    parent: usize,
    handles: u32,
    session: u32,
    key: usize,
    virtual_most: usize,
    virtual_size: usize,
    page_faults: u32,
    set_most: usize,
    set: usize,
}

fn not_yet(what: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        format!("{what} are not supported on windows yet"),
    )
}

/// The process list in the system's own form; `u64`s, for the alignment of [`Entry`].
fn list() -> io::Result<Vec<u64>> {
    crate::windows::may_look_at_all_processes();
    let mut size = 512 << 10;
    loop {
        let mut b = vec![0u64; size / 8];
        let mut n = 0;
        // SAFETY: `b` has `size` bytes, and the call writes no more than that.
        let r = unsafe {
            NtQuerySystemInformation(
                SystemProcessInformation,
                b.as_mut_ptr().cast(),
                size as u32,
                &mut n,
            )
        };
        if r >= 0 {
            return Ok(b);
        }
        if r != TOO_SMALL || size >= MOST {
            return Err(io::Error::other(format!("process list: status {r:#x}")));
        }
        size = (size * 2).max((n as usize + (64 << 10)).next_multiple_of(8));
    }
}

/// Each entry of the list with its name.
fn entries(b: &[u64]) -> Vec<(Entry, String)> {
    let mut out = Vec::new();
    let (bytes, mut at) = (size_of_val(b), 0usize);
    while at.is_multiple_of(8) && at + size_of::<Entry>() <= bytes {
        // SAFETY: the entry lies inside `b` and is aligned (both just checked); every field is
        // plain data, for which any bits are a value.
        let e = unsafe { *b.as_ptr().cast::<u8>().add(at).cast::<Entry>() };
        // SAFETY: the system put the name inside `b` too; `unicode` takes a null one as empty.
        out.push((e, unsafe { unicode(&e.name) }));
        if e.next == 0 {
            break;
        }
        at += e.next as usize;
    }
    out
}

/// # Safety
/// `s` is null or points to its `Length` bytes.
unsafe fn unicode(s: &UNICODE_STRING) -> String {
    if s.Buffer.is_null() {
        return String::new();
    }
    // SAFETY: the caller's; `Length` counts bytes.
    let units = unsafe { std::slice::from_raw_parts(s.Buffer, usize::from(s.Length) / 2) };
    String::from_utf16_lossy(units)
}

fn open(pid: u32, more: PROCESS_ACCESS_RIGHTS) -> Option<Owned> {
    // SAFETY: no pointers; a refused process gives a null handle, which `Owned` does not take.
    Owned::new(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | more, 0, pid) })
}

fn exe(h: HANDLE) -> Option<PathBuf> {
    let mut b = vec![0u16; 32_768];
    let mut n = b.len() as u32;
    // SAFETY: the handle is open and `b` has the `n` units the call may write.
    let ok = unsafe { QueryFullProcessImageNameW(h, 0, b.as_mut_ptr(), &mut n) };
    (ok != 0).then(|| PathBuf::from(OsString::from_wide(b.get(..n as usize).unwrap_or(&[]))))
}

/// The command line, split as Windows programs split it. Empty when it cannot be read.
fn args(h: HANDLE) -> Vec<OsString> {
    // a UNICODE_STRING and its text, of at most 65,534 bytes
    let mut b = vec![0u64; (size_of::<UNICODE_STRING>() + 65_536).div_ceil(8)];
    let mut n = 0;
    // SAFETY: the handle is open and `b` has the size given.
    let r = unsafe {
        NtQueryInformationProcess(
            h,
            ProcessCommandLineInformation,
            b.as_mut_ptr().cast::<c_void>(),
            size_of_val(b.as_slice()) as u32,
            &mut n,
        )
    };
    if r < 0 {
        return Vec::new();
    }
    // SAFETY: the call wrote the structure at the start of `b`, which is aligned for it.
    let s = unsafe { *b.as_ptr().cast::<UNICODE_STRING>() };
    if s.Buffer.is_null() || s.Length == 0 {
        return Vec::new(); // the splitter would answer with our own program's name
    }
    // SAFETY: the text is in `b` too.
    let mut line =
        unsafe { std::slice::from_raw_parts(s.Buffer, usize::from(s.Length) / 2) }.to_vec();
    line.push(0);
    let mut count = 0;
    // SAFETY: `line` ends with a NUL; the answer is `count` texts in one block to free.
    let v = unsafe { CommandLineToArgvW(line.as_ptr(), &mut count) };
    if v.is_null() {
        return Vec::new();
    }
    let out = (0..count.max(0) as usize)
        .map(|i| {
            // SAFETY: `i` is below the count, and each text ends with a NUL.
            unsafe {
                let p = *v.add(i);
                let n = (0..).take_while(|k| *p.add(*k) != 0).count();
                OsString::from_wide(std::slice::from_raw_parts(p, n))
            }
        })
        .collect();
    // SAFETY: the block came from the call above and is not used again.
    unsafe { LocalFree(v.cast()) };
    out
}

/// Boot as Windows time (100 ns since 1601), cut to a whole second as Linux's `btime` is, and
/// the seconds since then.
fn boot() -> (i64, f64) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::SystemTime::UNIX_EPOCH)
        .map_or(0, |d| (d.as_nanos() / 100) as i64);
    // SAFETY: no arguments, cannot fail.
    let up = (unsafe { GetTickCount64() } as i64).saturating_mul(10_000);
    let secs = (now - up).div_euclid(TICKS as i64);
    let at = secs * TICKS as i64;
    (at + EPOCH, (now - at) as f64 / TICKS as f64)
}

fn info(e: &Entry, name: String, want: Want, boot: i64) -> ProcInfo {
    let pid = e.pid as u32;
    let h = open(pid, 0);
    let h = h.as_ref();
    let uid = if want.lean {
        0
    } else {
        h.and_then(|h| crate::windows::process_user(h.get()))
            .or_else(|| crate::windows::process_owner(open(pid, READ_CONTROL)?.get()))
            // what Windows itself runs as, though nobody may ask it
            .or((pid == 4).then_some(18))
            .unwrap_or(NO_ID)
    };
    ProcInfo {
        pid,
        ppid: e.parent as u32,
        sid: e.session,
        tpgid: -1,
        uid,
        euid: uid,
        gid: NO_ID,
        egid: NO_ID,
        state: '?',
        priority: e.priority.into(),
        threads: e.threads.into(),
        vsz: e.virtual_size as u64,
        rss: e.set as u64,
        // "System" says 0; a clock set back since makes others older than the boot
        start_ticks: e.created.saturating_sub(boot).max(0) as u64,
        cpu_ticks: e.user.saturating_add(e.kernel).max(0) as u64,
        comm: name,
        args: h.map(|h| args(h.get())).unwrap_or_default(),
        exe: h.filter(|_| want.exe).and_then(|h| exe(h.get())),
        ..ProcInfo::default()
    }
}

impl ProcessSource for Windows {
    fn snapshot(&self, want: Want) -> io::Result<Snapshot> {
        let b = list()?;
        let (boot, uptime) = boot();
        let mut procs: Vec<ProcInfo> = entries(&b)
            .into_iter()
            .filter(|(e, _)| e.pid != 0)
            .map(|(e, n)| info(&e, n, want, boot))
            .collect();
        procs.sort_by_key(|p| p.pid);
        // SAFETY: plain numbers, for which all zeros is a value.
        let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
        m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        // SAFETY: `m` says its size and is what the call writes to.
        if unsafe { GlobalMemoryStatusEx(&mut m) } == 0 {
            return Err(last());
        }
        Ok(Snapshot {
            // Windows has no highest number: columns are as wide as today's
            pid_max: procs.last().map_or(0, |p| p.pid.into()).max(99_999),
            procs,
            ticks: TICKS,
            boot_secs: (boot - EPOCH) / TICKS as i64,
            uptime,
            mem_total: m.ullTotalPhys,
            page_size: crate::page_size(),
        })
    }

    fn one(&self, pid: u32, want: Want) -> io::Result<Option<ProcInfo>> {
        let b = list()?;
        let found = entries(&b)
            .into_iter()
            .find(|(e, _)| e.pid != 0 && e.pid == pid as usize);
        Ok(found.map(|(e, n)| info(&e, n, want, boot().0)))
    }

    fn threads(&self, _: u32, _: Want) -> io::Result<Option<Vec<ProcInfo>>> {
        Err(not_yet("threads"))
    }

    fn self_pid(&self) -> Option<u32> {
        Some(std::process::id())
    }

    fn open(&self, _: u32, _: Want) -> io::Result<Option<ProcHandle>> {
        Err(not_yet("signals"))
    }

    fn signal(&self, _: &ProcHandle, _: i32) -> io::Result<Signalled> {
        Err(not_yet("signals"))
    }

    fn socket_owners(&self) -> io::Result<Vec<crate::net::SockOwner>> {
        Err(not_yet("sockets"))
    }

    fn sockstat(&self) -> io::Result<crate::net::SockStat> {
        Err(not_yet("sockets"))
    }

    /// `uptime` in `/proc`'s format. The idle time is not known here and is written as 0; no
    /// `loadavg`, which Windows does not measure.
    fn read_file(&self, rel: &Path) -> io::Result<Vec<u8>> {
        match rel.to_str() {
            Some("uptime") => Ok(format!("{:.2} 0.00\n", boot().1).into_bytes()),
            _ => Err(io::Error::from(io::ErrorKind::NotFound)),
        }
    }

    fn list_dir(&self, _: &Path) -> io::Result<Vec<(OsString, bool)>> {
        Err(not_yet("the files of /proc"))
    }
}

pub(super) fn system() -> &'static dyn ProcessSource {
    &Windows
}

/// The `/proc` fixtures are read on Linux only.
pub(super) fn at(_: &Path) -> Box<dyn ProcessSource> {
    Box::new(Windows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_process_is_listed_as_it_is() {
        let s = Windows.snapshot(Want::ALL).unwrap();
        let me = s
            .procs
            .iter()
            .find(|p| p.pid == std::process::id())
            .unwrap();
        let ids = crate::sys().process_ids().unwrap();
        assert_eq!(me.uid, ids.uid);
        // the letters' case is the disk's in one and the caller's in the other
        let low = |p: PathBuf| p.to_string_lossy().to_lowercase();
        assert_eq!(
            me.exe.clone().map(low),
            std::env::current_exe().ok().map(low)
        );
        assert_eq!(me.args, std::env::args_os().collect::<Vec<_>>());
        let exe = std::env::current_exe().unwrap();
        assert_eq!(exe.file_name().unwrap().to_str(), Some(me.comm.as_str()));
        assert!(me.rss > 0 && me.vsz > 0 && me.threads > 0 && me.rss < s.mem_total);
        // it started less than an hour ago, and not in the future
        let now = crate::sys().now_ns();
        let age = now - s.start_ns(me);
        assert!((-2_000_000_000..3_600_000_000_000).contains(&age), "{age}");
        assert!(s.cputime_ns(me) < 3_600_000_000_000);
        assert_eq!(
            Windows.one(me.pid, Want::ALL).unwrap().unwrap().start_ticks,
            me.start_ticks
        );
    }

    #[test]
    fn the_idle_process_is_left_out_and_the_system_is_there() {
        let s = Windows.snapshot(Want::default()).unwrap();
        assert!(s.procs.iter().all(|p| p.pid != 0));
        let sys = s.procs.iter().find(|p| p.pid == 4).unwrap();
        assert_eq!((sys.comm.as_str(), sys.uid), ("System", 18));
        // an administrator sees who the services are; anybody sees no wrong name
        let name = crate::sys().user_name(18);
        assert!(name.as_deref().is_none_or(|n| n == "SYSTEM"), "{name:?}");
        assert!(s.procs.is_sorted_by_key(|p| p.pid));
        assert!(Windows.one(0, Want::ALL).unwrap().is_none());
        assert!(Windows.one(3, Want::ALL).unwrap().is_none());
    }

    /// The way for processes whose user is refused, tried on one whose user is known.
    #[test]
    fn the_owner_is_the_user_or_nobody() {
        crate::windows::may_look_at_all_processes();
        let me = open(std::process::id(), READ_CONTROL).unwrap();
        let user = crate::windows::process_user(me.get());
        assert!(user.is_some());
        // an administrator's programs belong to the group
        let owner = crate::windows::process_owner(me.get());
        assert!(owner.is_none() || owner == user, "{owner:?} {user:?}");
    }

    #[test]
    fn a_command_line_is_split_as_windows_does() {
        let mut c = std::process::Command::new("cmd")
            .args(["/c", "pause", "a b", "c\"d"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let p = Windows.one(c.id(), Want::ALL).unwrap().unwrap();
        assert_eq!(
            p.args.get(1..),
            Some(&["/c", "pause", "a b", "c\"d"].map(OsString::from)[..])
        );
        assert_eq!(p.ppid, std::process::id());
        c.kill().unwrap();
        c.wait().unwrap();
        assert!(
            Windows
                .one(c.id(), Want::ALL)
                .unwrap()
                .is_none_or(|q| q.start_ticks != p.start_ticks)
        );
    }

    #[test]
    fn uptime_is_since_boot() {
        let t = String::from_utf8(Windows.read_file(Path::new("uptime")).unwrap()).unwrap();
        let up: f64 = t.split(' ').next().unwrap().parse().unwrap();
        assert!(up > 1.0);
        let e = Windows.read_file(Path::new("loadavg")).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::NotFound);
    }
}
