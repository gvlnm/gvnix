//! Windows processes (desktop preview, 0.2). `NtQuerySystemInformation` lists every process with
//! its times and sizes, another user's too, without a right to open it. The user, the program's
//! path and the command line need the process opened; where Windows refuses, they are missing.
//!
//! Times are in Windows's 100 ns units since boot ([`TICKS`] per second). Process 0, "System
//! Idle Process", is left out: its CPU time is the time nothing ran.
//! What Windows does not have (process group, terminal, state, nice, …) is `platforms = UNIX` in
//! the row's schema. Threads are not there yet.
//!
//! Windows has no signals between processes: each that ends a Unix process unless it is handled
//! ends this one at once ([`TerminateProcess`]), so `TERM` gives it no time to save anything.

use super::*;
use crate::windows::{NO_ID, Owned, last};
use std::ffi::c_void;
use std::os::windows::ffi::OsStringExt as _;
use windows_sys::Wdk::System::SystemInformation::{
    NtQuerySystemInformation, SystemProcessInformation,
};
use windows_sys::Wdk::System::Threading::{
    NtQueryInformationProcess, ProcessBreakOnTermination, ProcessCommandLineInformation,
    ProcessImageInformation,
};
use windows_sys::Win32::Foundation::{HANDLE, LocalFree, UNICODE_STRING, WAIT_OBJECT_0};
use windows_sys::Win32::Storage::FileSystem::READ_CONTROL;
use windows_sys::Win32::System::ProcessStatus::{
    ENUM_PAGE_FILE_INFORMATION, K32EnumPageFilesW, K32GetPerformanceInfo, PERFORMANCE_INFORMATION,
};
use windows_sys::Win32::System::SystemInformation::{
    GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_ACCESS_RIGHTS, PROCESS_QUERY_INFORMATION,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
    QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject,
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

/// The open process: its number is not given to another while this is held.
pub(crate) type Pin = Owned;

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
    while at + size_of::<Entry>() <= bytes {
        // SAFETY: the entry lies inside `b` (just checked), aligned or not (Wine's are not); every
        // field is plain data, for which any bits are a value.
        let e: Entry = unsafe {
            b.as_ptr()
                .cast::<u8>()
                .add(at)
                .cast::<Entry>()
                .read_unaligned()
        };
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

/// Whether `pid` has ended, though Windows still lists it: for a moment after its end, and as
/// long as another program keeps it open.
fn still_listed(pid: u32) -> bool {
    open(pid, PROCESS_SYNCHRONIZE).is_some_and(|h| ended(h.get()))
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

fn user(pid: u32, h: Option<&Owned>) -> Option<u32> {
    h.and_then(|h| crate::windows::process_user(h.get()))
        .or_else(|| crate::windows::process_owner(open(pid, READ_CONTROL)?.get()))
        // what Windows itself runs as, though nobody may ask it
        .or_else(|| (pid == 4).then(crate::windows::system_user).flatten())
}

/// The user of a process, as `ps` shows it.
pub(crate) fn user_of(pid: u32) -> Option<u32> {
    user(pid, open(pid, 0).as_ref())
}

fn info(e: &Entry, name: String, want: Want, boot: i64) -> ProcInfo {
    let pid = e.pid as u32;
    let h = open(pid, 0);
    let h = h.as_ref();
    let uid = if want.lean {
        0
    } else {
        user(pid, h).unwrap_or(NO_ID)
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
            // nothing open or no threads: it has ended, or is one of the system's own
            .filter(|(e, _)| {
                let empty = e.handles == 0 || e.threads == 0;
                e.pid != 0 && !(empty && still_listed(e.pid as u32))
            })
            .map(|(e, n)| info(&e, n, want, boot))
            .collect();
        procs.sort_by_key(|p| p.pid);
        let mem_total = physical_memory().ok_or_else(last)?;
        Ok(Snapshot {
            // Windows has no highest number: columns are as wide as today's
            pid_max: procs.last().map_or(0, |p| p.pid.into()).max(99_999),
            procs,
            ticks: TICKS,
            boot_secs: (boot - EPOCH) / TICKS as i64,
            uptime,
            mem_total,
            page_size: crate::page_size(),
        })
    }

    fn one(&self, pid: u32, want: Want) -> io::Result<Option<ProcInfo>> {
        let b = list()?;
        let found = entries(&b)
            .into_iter()
            .find(|(e, _)| e.pid != 0 && e.pid == pid as usize)
            .filter(|_| !still_listed(pid));
        Ok(found.map(|(e, n)| info(&e, n, want, boot().0)))
    }

    fn threads(&self, _: u32, _: Want) -> io::Result<Option<Vec<ProcInfo>>> {
        Err(not_yet("threads"))
    }

    fn self_pid(&self) -> Option<u32> {
        Some(std::process::id())
    }

    fn open(&self, pid: u32, want: Want) -> io::Result<Option<ProcHandle>> {
        // process 0 is no process; `OpenProcess` takes 5 for 4
        if pid == 0 || pid % 4 != 0 {
            return Ok(None);
        }
        let rights = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE;
        // SAFETY: plain calls; the handle is closed by `Owned`.
        let h = unsafe {
            // the right to end the system itself (4) is never asked for
            let may_end = if pid > 4 {
                OpenProcess(rights | PROCESS_TERMINATE, 0, pid)
            } else {
                std::ptr::null_mut()
            };
            if may_end.is_null() {
                // still good for `kill -0` and for telling who it is
                OpenProcess(rights, 0, pid)
            } else {
                may_end
            }
        };
        let why = last();
        let Some(pin) = Owned::new(h) else {
            return match self.one(pid, want)? {
                Some(_) => Err(why),
                None => Ok(None),
            };
        };
        // read after the opening, so it is this process and not one before it
        Ok(match self.one(pid, want)? {
            Some(info) if !ended(pin.get()) => Some(ProcHandle { info, pin }),
            _ => None,
        })
    }

    fn signal(&self, p: &ProcHandle, sig: i32) -> io::Result<Signalled> {
        let h = p.pin.get();
        if ended(h) {
            return Ok(Signalled::Gone);
        }
        if sig == 0 {
            return Ok(Signalled::Sent);
        }
        if signal_name(sig).is_none() {
            return Err(io::Error::from(io::ErrorKind::InvalidInput));
        }
        if holds_windows_up(&p.info, critical(h)) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Windows needs this process and would stop with it",
            ));
        }
        // the status a shell on Unix shows for it
        // SAFETY: an open process.
        if unsafe { TerminateProcess(h, 128 + sig as u32) } == 0 {
            let e = last();
            return if ended(h) {
                Ok(Signalled::Gone)
            } else {
                Err(e)
            };
        }
        Ok(Signalled::Sent)
    }

    /// Everyone's: Windows says it of every socket. Not the descriptor.
    fn socket_owners(&self) -> io::Result<Vec<crate::net::SockOwner>> {
        let b = list()?;
        let names: std::collections::HashMap<u32, String> = entries(&b)
            .into_iter()
            .map(|(e, n)| (e.pid as u32, n))
            .collect();
        let mut out: Vec<_> = crate::net::held_sockets()?
            .into_iter()
            .filter_map(|(inode, pid)| {
                Some(crate::net::SockOwner {
                    inode,
                    pid,
                    comm: names.get(&pid)?.clone(),
                    fd: None,
                })
            })
            .collect();
        out.sort_by_key(|o| (o.pid, o.inode));
        // two sockets that look alike have one number
        out.dedup();
        Ok(out)
    }

    fn sockstat(&self) -> io::Result<crate::net::SockStat> {
        crate::net::socket_counts()
    }

    /// `uptime` and `meminfo` in `/proc`'s format. The idle time is not known here and is written as 0; no
    /// `loadavg`, which Windows does not measure.
    fn read_file(&self, rel: &Path) -> io::Result<Vec<u8>> {
        match rel.to_str() {
            Some("uptime") => Ok(format!("{:.2} 0.00\n", boot().1).into_bytes()),
            Some("meminfo") => meminfo().map(String::into_bytes),
            _ => Err(io::Error::from(io::ErrorKind::NotFound)),
        }
    }

    fn list_dir(&self, _: &Path) -> io::Result<Vec<(OsString, bool)>> {
        Err(not_yet("the files of /proc"))
    }
}

/// Whether the program was built for windows of its own (`notepad`) and not for a console. The
/// running process is asked, because its file may be only a name for another (`WindowsApps`).
/// `false` when Windows does not say.
pub fn has_no_console(pid: u32) -> bool {
    /// `SECTION_IMAGE_INFORMATION`: what the program's file says of itself.
    #[repr(C)]
    #[derive(Default)]
    struct Image {
        entry: usize,
        zero_bits: u32,
        most_stack: usize,
        stack: usize,
        subsystem: u32,
        more: [u32; 7],
    }
    const WINDOWS: u32 = 2;
    // SAFETY: no pointers; `Owned` takes no null handle.
    let Some(h) = Owned::new(unsafe { OpenProcess(PROCESS_QUERY_INFORMATION, 0, pid) }) else {
        return false;
    };
    let mut i = Image::default();
    // SAFETY: an open process, and a place of the size given for the answer.
    let r = unsafe {
        NtQueryInformationProcess(
            h.get(),
            ProcessImageInformation,
            (&raw mut i).cast(),
            size_of::<Image>() as u32,
            std::ptr::null_mut(),
        )
    };
    r >= 0 && i.subsystem == WINDOWS
}

/// Whether Windows stops when this process ends, in its own words; `None` where it cannot say
/// (Wine, which has no `IsProcessCritical` either: hence the call below it).
fn critical(h: HANDLE) -> Option<bool> {
    /// "No such question", "not made yet".
    const UNKNOWN: [i32; 2] = [0xC000_0003_u32 as i32, 0xC000_0002_u32 as i32];
    let mut yes = 0u32;
    // SAFETY: an open process, and a place of the size given for the answer.
    let r = unsafe {
        NtQueryInformationProcess(
            h,
            ProcessBreakOnTermination,
            (&raw mut yes).cast(),
            size_of::<u32>() as u32,
            std::ptr::null_mut(),
        )
    };
    match r {
        0.. => Some(yes != 0),
        r if UNKNOWN.contains(&r) => None,
        // asked and refused: better not
        _ => Some(true),
    }
}

/// A process that takes Windows down with it: by Windows' answer (`critical`), its number or its
/// name. All three, because a mistake here stops the computer.
fn holds_windows_up(p: &ProcInfo, critical: Option<bool>) -> bool {
    const NAMES: [&str; 8] = [
        "system",
        "registry",
        "smss.exe",
        "csrss.exe",
        "wininit.exe",
        "winlogon.exe",
        "services.exe",
        "lsass.exe",
    ];
    // a user's own program may have such a name; those of the system are not the user's, or are
    // not told
    let the_systems = critical.is_none() || matches!(p.uid, 18 | NO_ID);
    p.pid <= 4
        || critical == Some(true)
        || the_systems && NAMES.contains(&&*p.comm.to_ascii_lowercase())
}

/// Whether the process has ended (its handle outlives it).
fn ended(h: HANDLE) -> bool {
    // SAFETY: an open process; no waiting.
    unsafe { WaitForSingleObject(h, 0) == WAIT_OBJECT_0 }
}

/// The pages that hold nothing, and those that Windows can give at once but that still hold files.
/// The question has no documented name; Task Manager's numbers are these.
fn free_and_standby() -> Option<(u64, u64)> {
    const SYSTEM_MEMORY_LIST_INFORMATION: i32 = 80;
    // zeroed, free, modified, modified for no page file, bad, standby by priority (8), then
    // what was used again (8) and one more count
    let mut b = [0usize; 22];
    let mut n = 0;
    // SAFETY: `b` has the size given, which is the size of the answer.
    let e = unsafe {
        NtQuerySystemInformation(
            SYSTEM_MEMORY_LIST_INFORMATION,
            b.as_mut_ptr().cast(),
            size_of_val(&b) as u32,
            &mut n,
        )
    };
    (e == 0 && n as usize == size_of_val(&b))
        .then(|| ((b[0] + b[1]) as u64, b[5..13].iter().sum::<usize>() as u64))
}

/// Memory in `/proc/meminfo`'s format. What Windows can give at once is "available"; the part of
/// it that still holds files is `Cached`. Swap is the page files.
fn meminfo() -> io::Result<String> {
    // SAFETY: plain numbers, for which all zeros is a value.
    let mut m: PERFORMANCE_INFORMATION = unsafe { std::mem::zeroed() };
    m.cb = size_of::<PERFORMANCE_INFORMATION>() as u32;
    // SAFETY: `m` says its size and is what the call writes to.
    if unsafe { K32GetPerformanceInfo(&mut m, m.cb) } == 0 {
        return Err(last());
    }
    let page = m.PageSize as u64;
    let kib = |pages: u64| pages * page / 1024;
    let (all, available) = (m.PhysicalTotal as u64, m.PhysicalAvailable as u64);
    let (free, cached) = free_and_standby().unwrap_or_else(|| {
        let cached = (m.SystemCache as u64).min(available);
        (available - cached, cached)
    });
    // of one moment with its parts: memory changed between the two questions
    let available = free + cached;
    let mut swap = [0u64; 2];
    // SAFETY: `page_file` gets the address of `swap`, which outlives the call. With no page file
    // the call may fail, and swap is 0 then.
    unsafe { K32EnumPageFilesW(Some(page_file), (&raw mut swap).cast()) };
    Ok(format!(
        "MemTotal: {} kB\nMemFree: {} kB\nMemAvailable: {} kB\nBuffers: 0 kB\nCached: {} kB\n\
         SwapTotal: {} kB\nSwapFree: {} kB\n",
        kib(all),
        kib(free),
        kib(available),
        kib(cached),
        kib(swap[0]),
        kib(swap[0].saturating_sub(swap[1])),
    ))
}

/// Adds one page file's size and used part to the two sums at `sums`.
unsafe extern "system" fn page_file(
    sums: *mut c_void,
    f: *mut ENUM_PAGE_FILE_INFORMATION,
    _: *const u16,
) -> i32 {
    // SAFETY: `meminfo` passed the sums; Windows passes one page file.
    unsafe {
        let sums = &mut *sums.cast::<[u64; 2]>();
        sums[0] += (*f).TotalSize as u64;
        sums[1] += (*f).TotalInUse as u64;
    }
    1
}

pub(super) fn system() -> &'static dyn ProcessSource {
    &Windows
}

/// The `/proc` fixtures are read on Linux only.
pub(super) fn at(_: &Path) -> Box<dyn ProcessSource> {
    Box::new(Windows)
}

/// See [`crate::physical_memory`].
pub fn physical_memory() -> Option<u64> {
    // SAFETY: plain numbers, for which all zeros is a value.
    let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    // SAFETY: `m` says its size and is what the call writes to.
    (unsafe { GlobalMemoryStatusEx(&mut m) } != 0).then_some(m.ullTotalPhys)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_with_windows_is_told_from_one_for_the_console() {
        use std::os::windows::process::CommandExt as _;
        use windows_sys::Win32::System::Threading::CREATE_SUSPENDED;
        let kind = |exe: &str| {
            // it shows nothing: it is ended before its first step
            let mut c = std::process::Command::new(exe)
                .creation_flags(CREATE_SUSPENDED)
                .spawn()
                .unwrap();
            let is = has_no_console(c.id());
            c.kill().unwrap();
            c.wait().unwrap();
            is
        };
        assert!(kind("rundll32.exe"));
        assert!(!kind("cmd.exe"));
        assert!(!has_no_console(std::process::id()));
    }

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
    fn a_process_is_ended() {
        let mut c = std::process::Command::new("cmd")
            .args(["/c", "pause"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let s = system();
        let h = s.open(c.id(), Want::default()).unwrap().expect("it runs");
        assert_eq!(h.info().pid, c.id());
        assert!(matches!(s.signal(&h, 0), Ok(Signalled::Sent)));
        assert!(c.try_wait().unwrap().is_none(), "0 only asks");
        assert!(s.signal(&h, 12).is_err(), "no such signal here");
        assert!(matches!(s.signal(&h, 15), Ok(Signalled::Sent)));
        assert_eq!(c.wait().unwrap().code(), Some(128 + 15));
        assert!(matches!(s.signal(&h, 15), Ok(Signalled::Gone)));
        // held open, the ended process is still not taken for a live one
        assert!(s.open(c.id(), Want::default()).unwrap().is_none());
        assert!(s.open(0, Want::default()).unwrap().is_none());
    }

    /// Only asked: nothing here may end a process.
    #[test]
    fn windows_names_its_critical_processes() {
        crate::windows::may_look_at_all_processes();
        let me = open(std::process::id(), 0).unwrap();
        assert_ne!(critical(me.get()), Some(true));
        for p in Windows.snapshot(Want::default()).unwrap().procs {
            if ["csrss.exe", "wininit.exe", "smss.exe"].contains(&&*p.comm.to_ascii_lowercase()) {
                let c = open(p.pid, 0).and_then(|h| critical(h.get()));
                assert_ne!(c, Some(false), "{}", p.comm);
                assert!(holds_windows_up(&p, c), "{}: {c:?}", p.comm);
            }
        }
    }

    /// Never tried on a real one: where the refusal fails, the computer stops.
    #[test]
    fn what_holds_windows_up_is_known() {
        let p = |pid, comm: &str, uid| ProcInfo {
            pid,
            comm: comm.into(),
            uid,
            ..ProcInfo::default()
        };
        let holds_windows_up = |p: &ProcInfo| super::holds_windows_up(p, Some(false));
        assert!(holds_windows_up(&p(4, "System", 18)));
        assert!(holds_windows_up(&p(4, "", 1000)));
        assert!(holds_windows_up(&p(220, "csrss.exe", 18)));
        assert!(holds_windows_up(&p(220, "CSRSS.exe", NO_ID)));
        assert!(!holds_windows_up(&p(900, "csrss.exe", 1000)));
        assert!(!holds_windows_up(&p(900, "notepad.exe", NO_ID)));
        let up = |c, comm| super::holds_windows_up(&p(900, comm, 1000), c);
        assert!(up(Some(true), "notepad.exe"), "Windows' word");
        assert!(up(None, "csrss.exe"), "no word: the name alone");
        assert!(!up(None, "notepad.exe"));
    }

    #[test]
    fn memory_adds_up() {
        let t = String::from_utf8(system().read_file(Path::new("meminfo")).unwrap()).unwrap();
        let get = |k: &str| -> u64 {
            let l = t.lines().find(|l| l.starts_with(k)).expect(k);
            l.split_whitespace().nth(1).unwrap().parse().unwrap()
        };
        assert!(
            get("MemAvailable:") > 0 && get("MemAvailable:") <= get("MemTotal:"),
            "{t}"
        );
        assert_eq!(
            get("MemFree:") + get("Cached:"),
            get("MemAvailable:"),
            "{t}"
        );
        assert!(get("SwapFree:") <= get("SwapTotal:"), "{t}");
    }

    #[test]
    fn the_idle_process_is_left_out_and_the_system_is_there() {
        let s = Windows.snapshot(Want::default()).unwrap();
        assert!(s.procs.iter().all(|p| p.pid != 0));
        let sys = s.procs.iter().find(|p| p.pid == 4).unwrap();
        assert_eq!((sys.comm.as_str(), sys.uid), ("System", 18));
        // an administrator sees who the services are; anybody sees no wrong name
        let name = crate::sys().user_name(18);
        assert_eq!(name.as_deref(), Some("SYSTEM"));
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
        // `c` still holds it
        let all = Windows.snapshot(Want::default()).unwrap().procs;
        assert!(
            !all.iter()
                .any(|q| q.pid == c.id() && q.start_ticks == p.start_ticks)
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
