//! macOS processes (preview in 0.1, owner 2026-12-12): libproc (`proc_listallpids`,
//! `proc_pidinfo`, `proc_pidpath`) and `sysctl` (`kern.procargs2`, `kern.boottime`,
//! `hw.memsize`). Times are in 1/100 s ([`TICKS`]) so the shared [`Snapshot`] arithmetic holds.
//!
//! Another user's process (no root): see `bsd_of_other`; its arguments are refused too and
//! become its path, and its size, CPU time and threads are 0.
//! There are no pidfds: a handle pins the start time, and a signal first checks the pid still
//! names that process (a narrow window remains between that check and `kill`).
//! `read_file` answers `uptime`, `loadavg` and `sys/kernel/hostname` in `/proc`'s format (for
//! `uptime`); the rest of `/proc`, and threads are not on macOS yet.

use super::*;
use std::ffi::{CStr, OsStr};
use std::os::unix::ffi::OsStrExt as _;

/// The clock ticks this source counts in (the fixture's 100 per second).
const TICKS: u64 = 100;

/// macOS's signals (`<sys/signal.h>`), in number order.
pub(super) const SIGNALS: &[(&str, i32)] = &[
    ("HUP", 1),
    ("INT", 2),
    ("QUIT", 3),
    ("ILL", 4),
    ("TRAP", 5),
    ("ABRT", 6),
    ("EMT", 7),
    ("FPE", 8),
    ("KILL", 9),
    ("BUS", 10),
    ("SEGV", 11),
    ("SYS", 12),
    ("PIPE", 13),
    ("ALRM", 14),
    ("TERM", 15),
    ("URG", 16),
    ("STOP", 17),
    ("TSTP", 18),
    ("CONT", 19),
    ("CHLD", 20),
    ("TTIN", 21),
    ("TTOU", 22),
    ("IO", 23),
    ("XCPU", 24),
    ("XFSZ", 25),
    ("VTALRM", 26),
    ("PROF", 27),
    ("WINCH", 28),
    ("INFO", 29),
    ("USR1", 30),
    ("USR2", 31),
];

/// The pinned process's start time (seconds, microseconds): checked again before a signal.
pub(crate) struct Pin {
    start: (u64, u64),
}

struct Mac;

fn not_yet(what: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        format!("{what} are not supported on macOS yet"),
    )
}

/// `proc_pidinfo` into a `T`; `None` when the process is gone or not readable this way.
fn pidinfo<T>(pid: u32, flavor: libc::c_int) -> Option<T> {
    let mut v = std::mem::MaybeUninit::<T>::zeroed();
    let size = std::mem::size_of::<T>() as libc::c_int;
    // SAFETY: the buffer is `size` bytes of `T`, which the kernel fills whole or not at all
    // (a short count is refused below); every field of these C structs is plain data.
    let n =
        unsafe { libc::proc_pidinfo(pid as libc::c_int, flavor, 0, v.as_mut_ptr().cast(), size) };
    // SAFETY: the kernel wrote all `size` bytes.
    (n == size).then(|| unsafe { v.assume_init() })
}

fn c_str(b: &[libc::c_char]) -> String {
    let bytes: Vec<u8> = b
        .iter()
        .take_while(|c| **c != 0)
        .map(|c| *c as u8)
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// `sysctl` of a fixed-size value by MIB.
fn sysctl_mib<T>(mib: &mut [libc::c_int]) -> Option<T> {
    let mut v = std::mem::MaybeUninit::<T>::zeroed();
    let mut len = std::mem::size_of::<T>();
    // SAFETY: `len` bytes of `T`; the kernel writes at most `len` and says how many.
    let r = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as libc::c_uint,
            v.as_mut_ptr().cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    // SAFETY: the kernel wrote the whole value.
    (r == 0 && len == std::mem::size_of::<T>()).then(|| unsafe { v.assume_init() })
}

fn sysctl_name<T>(name: &CStr) -> Option<T> {
    let mut v = std::mem::MaybeUninit::<T>::zeroed();
    let mut len = std::mem::size_of::<T>();
    // SAFETY: as `sysctl_mib`, by name.
    let r = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            v.as_mut_ptr().cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    // SAFETY: the kernel wrote the whole value.
    (r == 0 && len == std::mem::size_of::<T>()).then(|| unsafe { v.assume_init() })
}

/// Boot time as (seconds, microseconds) since the epoch.
fn boot_time() -> (i64, i64) {
    sysctl_mib::<libc::timeval>(&mut [libc::CTL_KERN, libc::KERN_BOOTTIME])
        .map(|t| (t.tv_sec, i64::from(t.tv_usec)))
        .unwrap_or((0, 0))
}

fn now_us() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_micros() as i64)
        .unwrap_or(0)
}

/// `<mach/mach_time.h>` (libc's copy is deprecated in favour of the mach2 crate; this one
/// call does not need a crate).
#[repr(C)]
struct MachTimebase {
    numer: u32,
    denom: u32,
}

unsafe extern "C" {
    fn mach_timebase_info(info: *mut MachTimebase) -> libc::c_int;
}

/// Mach absolute time to nanoseconds (Apple silicon counts 24 MHz ticks; Intel counts ns).
fn mach_to_ns(t: u64) -> u64 {
    static TB: std::sync::OnceLock<(u32, u32)> = std::sync::OnceLock::new();
    let (numer, denom) = *TB.get_or_init(|| {
        let mut tb = MachTimebase { numer: 0, denom: 0 };
        // SAFETY: one plain struct, filled by the call.
        let r = unsafe { mach_timebase_info(&mut tb) };
        if r == 0 && tb.denom != 0 {
            (tb.numer, tb.denom)
        } else {
            (1, 1)
        }
    });
    (t as u128 * u128::from(numer) / u128::from(denom)) as u64
}

/// The command line from `kern.procargs2`: `argc`, the executable's path, padding, then the
/// arguments. Empty when not readable (another user's process, a zombie).
fn args(pid: u32) -> Vec<OsString> {
    let max: libc::c_int =
        sysctl_mib(&mut [libc::CTL_KERN, libc::KERN_ARGMAX]).unwrap_or(256 * 1024);
    let mut buf = vec![0u8; max.max(4096) as usize];
    let mut len = buf.len();
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid as libc::c_int];
    // SAFETY: `len` bytes of `buf`; the kernel writes at most that and says how many.
    let r = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            3,
            buf.as_mut_ptr().cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if r != 0 || len < 4 {
        return Vec::new();
    }
    let buf = &buf[..len];
    let argc = i32::from_ne_bytes([buf[0], buf[1], buf[2], buf[3]]).max(0) as usize;
    let mut i = 4;
    // the executable's path, then NULs up to the first argument
    while i < buf.len() && buf[i] != 0 {
        i += 1;
    }
    while i < buf.len() && buf[i] == 0 {
        i += 1;
    }
    let mut out = Vec::with_capacity(argc);
    while out.len() < argc && i < buf.len() {
        let end = buf[i..]
            .iter()
            .position(|b| *b == 0)
            .map_or(buf.len(), |p| i + p);
        out.push(OsStr::from_bytes(&buf[i..end]).to_os_string());
        i = end + 1;
    }
    out
}

fn exe(pid: u32) -> Option<PathBuf> {
    let mut buf = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: `buf` is the size the call is told.
    let n = unsafe {
        libc::proc_pidpath(
            pid as libc::c_int,
            buf.as_mut_ptr().cast(),
            buf.len() as u32,
        )
    };
    (n > 0).then(|| PathBuf::from(OsStr::from_bytes(&buf[..n as usize])))
}

fn cwd(pid: u32) -> Option<PathBuf> {
    let v: libc::proc_vnodepathinfo = pidinfo(pid, libc::PROC_PIDVNODEPATHINFO)?;
    // `vip_path` is MAXPATHLEN chars, declared as 32 × 32
    // SAFETY: a [[c_char; 32]; 32] is 1024 contiguous c_chars.
    let flat: &[libc::c_char; 1024] = unsafe { &*(&v.pvi_cdir.vip_path as *const _ as *const _) };
    let s: Vec<u8> = flat
        .iter()
        .take_while(|c| **c != 0)
        .map(|c| *c as u8)
        .collect();
    (!s.is_empty()).then(|| PathBuf::from(OsStr::from_bytes(&s)))
}

/// `struct kinfo_proc` (`kern.proc.pid`) is 648 bytes; libc does not declare it. The offsets
/// are `<sys/sysctl.h>`'s and `<sys/proc.h>`'s on 64-bit, checked on a Mac against the same
/// process's `proc_bsdinfo`: `p_starttime` (timeval) at 0, `p_pid` 40, `p_nice` 242, `e_ppid`
/// 560, `e_pgid` 564, `e_tdev` 572, `e_tpgid` 576.
const KINFO_SIZE: usize = 648;

/// Another user's process without root: `PROC_PIDTASKALLINFO` and `PROC_PIDTBSDINFO` are
/// refused (EPERM, measured on macOS 27), `PROC_PIDT_SHORTBSDINFO` and `kern.proc.pid`
/// are not. `proc_bsdinfo`'s fields from those two.
fn bsd_of_other(pid: u32) -> Option<libc::proc_bsdinfo> {
    let short: libc::proc_bsdshortinfo = pidinfo(pid, libc::PROC_PIDT_SHORTBSDINFO)?;
    let mut k = [0u8; KINFO_SIZE];
    let mut len = KINFO_SIZE;
    let mut mib = [
        libc::CTL_KERN,
        libc::KERN_PROC,
        libc::KERN_PROC_PID,
        pid as libc::c_int,
    ];
    // SAFETY: `len` bytes of `k`; the kernel writes at most that and says how many.
    let r = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            4,
            k.as_mut_ptr().cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if r != 0 || len != KINFO_SIZE {
        return None;
    }
    let u32_at = |o: usize| u32::from_ne_bytes([k[o], k[o + 1], k[o + 2], k[o + 3]]);
    let u64_at = |o: usize| u64::from(u32_at(o)) | u64::from(u32_at(o + 4)) << 32;
    if u32_at(40) != pid {
        return None;
    }
    // SAFETY: plain data; the fields not set below stay 0.
    let mut b: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    b.pbi_pid = short.pbsi_pid;
    b.pbi_ppid = short.pbsi_ppid;
    b.pbi_pgid = short.pbsi_pgid;
    b.pbi_status = short.pbsi_status;
    b.pbi_comm = short.pbsi_comm;
    b.pbi_flags = short.pbsi_flags;
    b.pbi_uid = short.pbsi_uid;
    b.pbi_gid = short.pbsi_gid;
    b.pbi_ruid = short.pbsi_ruid;
    b.pbi_rgid = short.pbsi_rgid;
    b.pbi_start_tvsec = u64_at(0);
    b.pbi_start_tvusec = u64::from(u32_at(8));
    b.pbi_nice = i32::from(k[242] as i8);
    b.e_tdev = u32_at(572);
    b.e_tpgid = u32_at(576);
    Some(b)
}

/// The processor time that one of our own processes has used, in ns.
pub(crate) fn cpu_ns(pid: u32) -> Option<u64> {
    let t: libc::proc_taskinfo = pidinfo(pid, libc::PROC_PIDTASKINFO)?;
    Some(mach_to_ns(
        t.pti_total_user.saturating_add(t.pti_total_system),
    ))
}

/// A process's start time (seconds, microseconds), whoever owns it.
fn start_of(pid: u32) -> Option<(u64, u64)> {
    let b = match pidinfo::<libc::proc_bsdinfo>(pid, libc::PROC_PIDTBSDINFO) {
        Some(b) => b,
        None => bsd_of_other(pid)?,
    };
    Some((b.pbi_start_tvsec, b.pbi_start_tvusec))
}

/// One process; `None` when it is gone.
fn read(pid: u32, want: Want, boot: (i64, i64)) -> Option<ProcInfo> {
    let (bsd, task) = match pidinfo::<libc::proc_taskallinfo>(pid, libc::PROC_PIDTASKALLINFO) {
        Some(all) => (all.pbsd, Some(all.ptinfo)),
        None => (bsd_of_other(pid)?, None),
    };
    let started_us = bsd.pbi_start_tvsec as i64 * 1_000_000 + bsd.pbi_start_tvusec as i64;
    let boot_us = boot.0 * 1_000_000 + boot.1;
    let start_ticks = ((started_us - boot_us).max(0) as u64) * TICKS / 1_000_000;
    let running = task.as_ref().is_some_and(|t| t.pti_numrunning > 0);
    let state = match bsd.pbi_status {
        libc::SZOMB => 'Z',
        libc::SSTOP => 'T',
        libc::SIDL => 'I',
        _ if running => 'R',
        _ => 'S',
    };
    let tty = (bsd.e_tdev != u32::MAX && bsd.e_tdev != 0)
        .then_some(((bsd.e_tdev >> 24) & 0xff, bsd.e_tdev & 0xff_ffff));
    let comm = comm(&bsd);
    let (vsz, rss, cpu_ticks, threads, priority, policy) = match &task {
        Some(t) => (
            t.pti_virtual_size,
            t.pti_resident_size,
            mach_to_ns(t.pti_total_user.saturating_add(t.pti_total_system)) * TICKS / 1_000_000_000,
            i64::from(t.pti_threadnum),
            i64::from(t.pti_priority),
            Some(t.pti_policy as u32),
        ),
        None => (0, 0, 0, 0, 0, None),
    };
    Some(ProcInfo {
        pid: bsd.pbi_pid,
        ppid: bsd.pbi_ppid,
        pgid: bsd.pbi_pgid,
        // macOS's libproc gives no session id
        sid: 0,
        tty,
        tpgid: if tty.is_some() {
            i64::from(bsd.e_tpgid)
        } else {
            -1
        },
        flags: bsd.pbi_flags,
        processor: None,
        policy,
        locked: 0,
        uid: bsd.pbi_ruid,
        euid: bsd.pbi_uid,
        gid: bsd.pbi_rgid,
        egid: bsd.pbi_gid,
        state,
        nice: i64::from(bsd.pbi_nice),
        priority,
        threads,
        vsz,
        rss,
        start_ticks,
        cpu_ticks,
        comm,
        args: if state == 'Z' {
            Vec::new()
        } else {
            // refused (another user's process): its path, as macOS's ps shows it
            let a = args(pid);
            if a.is_empty() {
                exe(pid)
                    .map(|p| vec![p.into_os_string()])
                    .unwrap_or_default()
            } else {
                a
            }
        },
        exe: if want.exe { exe(pid) } else { None },
        cwd: if want.cwd { cwd(pid) } else { None },
        wchan: None,
    })
}

/// The user that a process runs as.
pub(crate) fn uid_of(pid: u32) -> Option<u32> {
    let b: libc::proc_bsdshortinfo = pidinfo(pid, libc::PROC_PIDT_SHORTBSDINFO)?;
    Some(b.pbsi_uid)
}

/// The name that `ps` shows.
pub(crate) fn comm_of(pid: u32) -> Option<String> {
    let b = match pidinfo::<libc::proc_bsdinfo>(pid, libc::PROC_PIDTBSDINFO) {
        Some(b) => b,
        None => bsd_of_other(pid)?,
    };
    Some(comm(&b))
}

fn comm(b: &libc::proc_bsdinfo) -> String {
    let name = c_str(&b.pbi_name);
    if name.is_empty() {
        c_str(&b.pbi_comm)
    } else {
        name
    }
}

pub(crate) fn all_pids() -> io::Result<Vec<u32>> {
    // SAFETY: a null buffer asks for the count only.
    let n = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    if n < 0 {
        return Err(io::Error::last_os_error());
    }
    let mut pids = vec![0 as libc::c_int; n as usize + 64];
    let bytes = (pids.len() * std::mem::size_of::<libc::c_int>()) as libc::c_int;
    // SAFETY: `pids` holds `bytes` bytes.
    let n = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), bytes) };
    if n < 0 {
        return Err(io::Error::last_os_error());
    }
    pids.truncate(n as usize);
    let mut v: Vec<u32> = pids
        .into_iter()
        .filter(|p| *p > 0)
        .map(|p| p as u32)
        .collect();
    v.sort_unstable();
    v.dedup();
    Ok(v)
}

impl ProcessSource for Mac {
    fn snapshot(&self, want: Want) -> io::Result<Snapshot> {
        let boot = boot_time();
        let procs = all_pids()?
            .into_iter()
            .filter_map(|p| read(p, want, boot))
            .collect();
        let up_us = now_us() - (boot.0 * 1_000_000 + boot.1);
        Ok(Snapshot {
            procs,
            ticks: TICKS,
            boot_secs: boot.0,
            uptime: up_us.max(0) as f64 / 1e6,
            mem_total: sysctl_name::<u64>(c"hw.memsize").unwrap_or(0),
            // PID_MAX in <sys/proc_internal.h>
            pid_max: 99_999,
            // SAFETY: no arguments.
            page_size: unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(1) as u64,
        })
    }

    fn one(&self, pid: u32, want: Want) -> io::Result<Option<ProcInfo>> {
        Ok(read(pid, want, boot_time()))
    }

    fn self_pid(&self) -> Option<u32> {
        Some(std::process::id())
    }

    fn threads(&self, _: u32, _: Want) -> io::Result<Option<Vec<ProcInfo>>> {
        Err(not_yet("threads"))
    }

    fn open(&self, pid: u32, want: Want) -> io::Result<Option<ProcHandle>> {
        let Some(info) = read(pid, want, boot_time()) else {
            return Ok(None);
        };
        let Some(start) = start_of(pid) else {
            return Ok(None);
        };
        Ok(Some(ProcHandle {
            info,
            pin: Pin { start },
        }))
    }

    fn signal(&self, h: &ProcHandle, sig: i32) -> io::Result<Signalled> {
        let pid = h.info.pid;
        if start_of(pid) != Some(h.pin.start) {
            return Ok(Signalled::Gone);
        }
        // SAFETY: plain kill(2) of a pid just checked to be the pinned process.
        if unsafe { libc::kill(pid as libc::pid_t, sig) } == 0 {
            return Ok(Signalled::Sent);
        }
        let e = io::Error::last_os_error();
        match e.raw_os_error() {
            Some(libc::ESRCH) => Ok(Signalled::Gone),
            _ => Err(e),
        }
    }

    fn socket_owners(&self) -> io::Result<Vec<crate::net::SockOwner>> {
        crate::net::socket_owners()
    }

    fn sockstat(&self) -> io::Result<crate::net::SockStat> {
        crate::net::socket_counts()
    }

    fn read_file(&self, rel: &Path) -> io::Result<Vec<u8>> {
        match rel.to_str() {
            Some("uptime") => {
                let b = boot_time();
                let up = (now_us() - (b.0 * 1_000_000 + b.1)).max(0) as f64 / 1e6;
                // the idle time is not counted on macOS
                Ok(format!("{up:.2} 0.00\n").into_bytes())
            }
            Some("loadavg") => {
                let mut l = [0f64; 3];
                // SAFETY: three doubles.
                if unsafe { libc::getloadavg(l.as_mut_ptr(), 3) } != 3 {
                    return Err(io::Error::last_os_error());
                }
                let n = all_pids().map(|v| v.len()).unwrap_or(0);
                Ok(format!("{:.2} {:.2} {:.2} 1/{n} 0\n", l[0], l[1], l[2]).into_bytes())
            }
            Some("sys/kernel/hostname") => {
                let h = nix::unistd::gethostname().map_err(io::Error::from)?;
                let mut v = h.as_bytes().to_vec();
                v.push(b'\n');
                Ok(v)
            }
            _ => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                format!(
                    "/proc/{} is not on macOS (not supported yet)",
                    rel.display()
                ),
            )),
        }
    }

    fn list_dir(&self, rel: &Path) -> io::Result<Vec<(OsString, bool)>> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!(
                "/proc/{} is not on macOS (not supported yet)",
                rel.display()
            ),
        ))
    }
}

pub(super) fn system() -> &'static dyn ProcessSource {
    &Mac
}

/// A `/proc`-layout fixture is Linux's; on macOS the hook reads nothing.
pub(super) fn at(_: &Path) -> Box<dyn ProcessSource> {
    struct NoFixture;
    impl ProcessSource for NoFixture {
        fn snapshot(&self, _: Want) -> io::Result<Snapshot> {
            Err(not_yet("/proc fixtures"))
        }
        fn one(&self, _: u32, _: Want) -> io::Result<Option<ProcInfo>> {
            Err(not_yet("/proc fixtures"))
        }
        fn self_pid(&self) -> Option<u32> {
            None
        }
        fn threads(&self, _: u32, _: Want) -> io::Result<Option<Vec<ProcInfo>>> {
            Err(not_yet("/proc fixtures"))
        }
        fn open(&self, _: u32, _: Want) -> io::Result<Option<ProcHandle>> {
            Err(not_yet("/proc fixtures"))
        }
        fn signal(&self, _: &ProcHandle, _: i32) -> io::Result<Signalled> {
            Err(not_yet("/proc fixtures"))
        }
        fn socket_owners(&self) -> io::Result<Vec<crate::net::SockOwner>> {
            Err(not_yet("/proc fixtures"))
        }
        fn sockstat(&self) -> io::Result<crate::net::SockStat> {
            Err(not_yet("/proc fixtures"))
        }
        fn read_file(&self, _: &Path) -> io::Result<Vec<u8>> {
            Err(not_yet("/proc fixtures"))
        }
        fn list_dir(&self, _: &Path) -> io::Result<Vec<(OsString, bool)>> {
            Err(not_yet("/proc fixtures"))
        }
    }
    Box::new(NoFixture)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_process_is_listed_with_its_arguments_and_path() {
        let me = std::process::id();
        let s = system().snapshot(Want::ALL).unwrap();
        let p = s.procs.iter().find(|p| p.pid == me).expect("this process");
        assert_eq!(p.args.len(), std::env::args_os().count(), "{:?}", p.args);
        assert_eq!(p.exe.as_deref(), std::env::current_exe().ok().as_deref());
        assert_eq!(p.cwd, std::env::current_dir().ok());
        assert!(p.rss > 0 && p.threads >= 1, "{p:?}");
        let launchd = s
            .procs
            .iter()
            .find(|p| p.pid == 1)
            .expect("launchd (root's)");
        assert_eq!(launchd.ppid, 0);
        assert_eq!(launchd.args, [OsString::from("/sbin/launchd")]);
        assert!(
            launchd.start_ticks < 100 * 3600,
            "started at boot: {launchd:?}"
        );
        assert!(s.uptime > 0.0 && s.mem_total > 0);
    }

    #[test]
    fn a_signal_reaches_the_pinned_process_and_not_a_gone_one() {
        let mut c = std::process::Command::new("/bin/sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let h = system()
            .open(c.id(), Want::default())
            .unwrap()
            .expect("the child");
        assert_eq!(system().signal(&h, 0).unwrap(), Signalled::Sent);
        assert_eq!(system().signal(&h, 9).unwrap(), Signalled::Sent);
        c.wait().unwrap();
        assert_eq!(system().signal(&h, 9).unwrap(), Signalled::Gone);
    }
}
