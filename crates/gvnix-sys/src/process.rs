//! Processes (M5.5, docs/03 §8.5): a snapshot of the system's processes and race-free
//! signals, behind [`ProcessSource`] so each platform has its own implementation. Linux
//! and Android read `/proc` with the `procfs` crate; macOS (preview, 0.1) libproc and sysctl
//! (`process_mac.rs`), Windows its process list (`process_win.rs`); the other platforms are
//! `Unsupported` for now.
//!
//! A process that vanishes while it is read is skipped, as procps skips it. A file that
//! cannot be read (another user's `exe` or `cwd`, `hidepid`) leaves its field `None`.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

/// One process, as read from the system. Times are in the kernel's clock ticks since boot
/// (`stat(5)`): [`Snapshot`] turns them into wall time.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProcInfo {
    pub pid: u32,
    pub ppid: u32,
    pub pgid: u32,
    pub sid: u32,
    /// The controlling terminal's device numbers (major, minor); `None` without one.
    pub tty: Option<(u32, u32)>,
    /// The terminal's foreground process group (`-1` without a terminal): `ps` marks the
    /// processes of that group with `+` in STAT.
    pub tpgid: i64,
    /// The kernel's `PF_*` flags (`stat` field 9): `ps -l`'s F column.
    pub flags: u32,
    /// The CPU it last ran on (`ps -F`'s PSR).
    pub processor: Option<u32>,
    /// Scheduling policy (`stat` field 41; `sched(7)`: 0 normal, 1 FIFO, 2 RR, 3 batch,
    /// 5 idle): `ps` prints `-` for NI unless it is 0 or 3.
    pub policy: Option<u32>,
    /// Locked memory in bytes (`VmLck`): `ps` marks STAT with `L` when it is not 0.
    pub locked: u64,
    pub uid: u32,
    pub euid: u32,
    pub gid: u32,
    pub egid: u32,
    /// `R`, `S`, `D`, `Z`, `T`, `t`, `I`, … (`stat` field 3).
    pub state: char,
    pub nice: i64,
    pub priority: i64,
    pub threads: i64,
    /// Virtual size in bytes.
    pub vsz: u64,
    /// Resident set in bytes.
    pub rss: u64,
    /// Start, in clock ticks after boot (also the process's identity with `pid`).
    pub start_ticks: u64,
    /// User + system CPU time, in clock ticks.
    pub cpu_ticks: u64,
    pub comm: String,
    /// The command line (empty for kernel threads and zombies).
    pub args: Vec<OsString>,
    /// `None` when not asked for ([`Want`]) or not readable.
    pub exe: Option<PathBuf>,
    pub cwd: Option<PathBuf>,
    /// The kernel function it sleeps in (`/proc/<pid>/wchan`; `ps -l`'s WCHAN); `None` when
    /// not asked for or not readable, `Some("")` when running.
    pub wchan: Option<String>,
}

impl ProcInfo {
    /// What [`ProcessSource::signal`] needs to be sure it reaches this process.
    pub fn reference(&self) -> ProcRef {
        ProcRef {
            pid: self.pid,
            start_ticks: self.start_ticks,
        }
    }
}

/// A process as a snapshot saw it: its pid and start time. The start time is in clock
/// ticks (10 ms), so it tells processes apart only roughly: a signal goes through a
/// [`ProcHandle`], whose details are read after the process was pinned.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ProcRef {
    pub pid: u32,
    pub start_ticks: u64,
}

/// The system values the per-process times and shares are computed from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub procs: Vec<ProcInfo>,
    /// Clock ticks per second (`sysconf(_SC_CLK_TCK)`).
    pub ticks: u64,
    /// Boot time, seconds since the Unix epoch (`btime`).
    pub boot_secs: i64,
    /// Seconds since boot when the snapshot was taken.
    pub uptime: f64,
    /// `MemTotal`, in bytes.
    pub mem_total: u64,
    /// `kernel.pid_max`: procps sizes its pid columns to its digits.
    pub pid_max: u64,
    /// Bytes per page (`ps`'s SZ is the virtual size in pages).
    pub page_size: u64,
}

impl Snapshot {
    /// When `p` started, in nanoseconds since the Unix epoch.
    pub fn start_ns(&self, p: &ProcInfo) -> i64 {
        let t = self.ticks.max(1);
        self.boot_secs * 1_000_000_000 + (p.start_ticks as i128 * 1_000_000_000 / t as i128) as i64
    }

    /// CPU time used, in nanoseconds.
    pub fn cputime_ns(&self, p: &ProcInfo) -> u64 {
        (p.cpu_ticks as u128 * 1_000_000_000 / self.ticks.max(1) as u128) as u64
    }

    /// procps's `%CPU`: CPU time over the time since the process started, × 100.
    pub fn pcpu(&self, p: &ProcInfo) -> f64 {
        let t = self.ticks.max(1) as f64;
        let age = self.uptime - p.start_ticks as f64 / t;
        if age <= 0.0 {
            return 0.0;
        }
        100.0 * (p.cpu_ticks as f64 / t) / age
    }

    /// procps's `%MEM`: resident set over `MemTotal`, × 100.
    pub fn pmem(&self, p: &ProcInfo) -> f64 {
        if self.mem_total == 0 {
            return 0.0;
        }
        100.0 * p.rss as f64 / self.mem_total as f64
    }
}

/// What a read of a process covers beyond `stat` and `cmdline` (docs/03 §8.5: Stat).
/// The default reads `status` too, and a snapshot the system's values; `exe`, `cwd` and
/// `wchan` each cost a further read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Want {
    pub exe: bool,
    pub cwd: bool,
    pub wchan: bool,
    /// A name matcher's read (api-0.105; pidof, killall5's `stat` and `cmdline`): no
    /// `status`, so `uid`, `euid`, `gid`, `egid` and `locked` are 0 and `rss` is `stat`'s;
    /// and a snapshot skips `/proc/stat`, `uptime`, `meminfo` and `kernel/pid_max`, so its
    /// `boot_secs`, `uptime`, `mem_total` and `pid_max` are 0. Only for a caller that
    /// reads none of those.
    pub lean: bool,
}

impl Want {
    pub const ALL: Want = Want {
        exe: true,
        cwd: true,
        wchan: true,
        lean: false,
    };

    /// [`Want::lean`] alone: pid, state, ids of stat, comm and args.
    pub const LEAN: Want = Want {
        exe: false,
        cwd: false,
        wchan: false,
        lean: true,
    };
}

/// A process pinned for signalling (a pidfd on Linux): [`ProcHandle::info`] was read after
/// the pin was taken, and the process was still alive after the read, so it describes the
/// pinned process even if its pid is reused at any moment. A signal through the handle
/// reaches that process or none. Decide from `info` (pkill matches its pattern again),
/// then [`ProcessSource::signal`].
pub struct ProcHandle {
    info: ProcInfo,
    #[cfg_attr(not(any(target_os = "linux", target_os = "android")), allow(dead_code))]
    pin: imp_proc::Pin,
}

impl ProcHandle {
    pub fn info(&self) -> &ProcInfo {
        &self.info
    }

    /// Whether this is the process a snapshot saw as `r` (same pid and start time).
    pub fn is(&self, r: &ProcRef) -> bool {
        self.info.reference() == *r
    }
}

impl std::fmt::Debug for ProcHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProcHandle")
            .field("pid", &self.info.pid)
            .finish()
    }
}

/// What happened to a signal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signalled {
    /// Delivered (or, for signal 0, the process exists and may be signalled).
    Sent,
    /// The process is gone: it exited, or its pid now names another process.
    Gone,
}

/// Where processes come from. [`process_source`] is the system's; [`process_source_at`]
/// reads a fixture tree in `/proc` layout (`GVNIX_TEST_PROC`).
pub trait ProcessSource: Send + Sync {
    /// Every process, in pid order.
    fn snapshot(&self, want: Want) -> io::Result<Snapshot>;
    /// One process; `None` when it does not exist.
    fn one(&self, pid: u32, want: Want) -> io::Result<Option<ProcInfo>>;
    /// This process's pid (`/proc/self`); in a fixture, the target of its `self` link.
    fn self_pid(&self) -> Option<u32>;
    /// The threads of process `pid` (api-0.114, `ps -L`/`-T`): `/proc/<pid>/task/<tid>/`,
    /// each read as a process is (its `pid` is the thread id, `comm` the thread's name), in
    /// thread-id order; a thread that ends while it is read is left out. `None` when the
    /// process does not exist. In a fixture, `<root>/<pid>/task/<tid>/`.
    fn threads(&self, pid: u32, want: Want) -> io::Result<Option<Vec<ProcInfo>>>;
    /// Pins process `pid` and reads it (see [`ProcHandle`]); `None` when it does not exist.
    fn open(&self, pid: u32, want: Want) -> io::Result<Option<ProcHandle>>;
    /// Sends `sig` (0: only check) to the pinned process, and to no other: one that has
    /// exited is [`Signalled::Gone`]. `PermissionDenied` when it may not be signalled.
    fn signal(&self, h: &ProcHandle, sig: i32) -> io::Result<Signalled>;
    /// Who holds each socket (api-0.100, M5.6: `ss -p`): every `socket:[inode]` among the
    /// open descriptors of every process this user may read, in pid then fd order. A
    /// process that vanishes, or whose `fd` directory is not readable, is skipped (as ss
    /// skips it). In a fixture, the `fd/` links of `<root>/<pid>/`.
    fn socket_owners(&self) -> io::Result<Vec<crate::net::SockOwner>>;
    /// `/proc/net/sockstat` then `sockstat6` (api-0.101, M5.6: `ss -s`): one entry per line,
    /// `("TCP", [("inuse", 1), ("orphan", 0), …])`, `("sockets", [("used", 36)])`, in file
    /// order. A missing `sockstat6` (no IPv6) adds nothing. In a fixture, `<root>/net/`.
    fn sockstat(&self) -> io::Result<crate::net::SockStat>;
    /// A file under `/proc` (api-0.131: `free`, `vmstat`, `uptime`, `sysctl`, `pmap`), read to
    /// its end (at most [`PROC_FILE_MAX`] bytes): `rel` is relative and plain (`meminfo`,
    /// `sys/kernel/hostname`, `1234/maps`; no `..`, no root). `NotFound` when it does not
    /// exist. In a fixture, `<root>/<rel>`.
    fn read_file(&self, rel: &Path) -> io::Result<Vec<u8>>;
    /// The entries of a directory under `/proc` (api-0.131, `sysctl -a`: `sys/…`), sorted by
    /// name, each with whether it is a directory (links are not followed). `rel` as for
    /// [`ProcessSource::read_file`]; empty is `/proc` itself.
    fn list_dir(&self, rel: &Path) -> io::Result<Vec<(OsString, bool)>>;
}

/// The most [`ProcessSource::read_file`] reads (16 MiB): a `maps` of a huge process fits.
#[cfg(any(target_os = "linux", target_os = "android"))]
pub const PROC_FILE_MAX: usize = 16 << 20;

/// `rel` names something under `/proc`: relative, only plain components.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn proc_rel(rel: &Path) -> io::Result<&Path> {
    use std::path::Component;
    if rel.components().all(|c| matches!(c, Component::Normal(_))) {
        Ok(rel)
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("not a plain path under /proc: {}", rel.display()),
        ))
    }
}

/// The system's processes.
pub fn process_source() -> &'static dyn ProcessSource {
    imp_proc::system()
}

/// A fixture tree in `/proc` layout (the `GVNIX_TEST_PROC` hook): `<root>/<pid>/stat`,
/// `status`, `cmdline`, links `exe` and `cwd`; `<root>/stat` (`btime`), `uptime`,
/// `meminfo`. Clock ticks are 100 per second. A signal is not sent: the line
/// `<pid> <start_ticks> <sig>` is appended to `<root>/signals`; a process whose directory is
/// gone, or whose start time changed, since it was opened is [`Signalled::Gone`].
///
/// A reused pid (api-0.98, 0.99): when `<root>/reused/<pid>/` exists, the snapshot lists
/// `<root>/<pid>/` but [`ProcessSource::open`] reads `reused/<pid>/`, the process the pid
/// names by the time it is pinned. Its handle is not the snapshot's process
/// ([`ProcHandle::is`] is false); as a pidfd would, it names the new process, so a signal
/// through it reaches that one (logged with its start time). The caller decides from
/// [`ProcHandle::info`] whether to send.
pub fn process_source_at(root: &Path) -> Box<dyn ProcessSource> {
    imp_proc::at(root)
}

/// Signal names and numbers of this platform, in `kill -l` order (numbers ascending).
/// Shared by `pkill`, `pgrep` and a later `kill`.
pub fn signals() -> &'static [(&'static str, i32)] {
    imp_proc::SIGNALS
}

/// A signal by name (`TERM`, `SIGTERM`, case-insensitive) or number (`15`, `0`).
pub fn signal_number(s: &str) -> Option<i32> {
    if let Ok(n) = s.parse::<i32>() {
        return (n == 0 || signals().iter().any(|(_, k)| *k == n)).then_some(n);
    }
    let up = s.to_ascii_uppercase();
    let name = up.strip_prefix("SIG").unwrap_or(&up);
    signals().iter().find(|(n, _)| *n == name).map(|(_, k)| *k)
}

/// The name of signal `n` (without `SIG`), if it has one.
pub fn signal_name(n: i32) -> Option<&'static str> {
    signals().iter().find(|(_, k)| *k == n).map(|(s, _)| *s)
}

#[cfg(any(target_os = "linux", target_os = "android"))]
mod imp_proc {
    use super::*;
    use std::io::Write;

    /// Linux's numbers (`signal(7)`, x86/ARM), procps's names; the real-time range is
    /// `RTMIN..RTMAX` and is not named one by one here.
    pub(super) const SIGNALS: &[(&str, i32)] = &[
        ("HUP", 1),
        ("INT", 2),
        ("QUIT", 3),
        ("ILL", 4),
        ("TRAP", 5),
        ("ABRT", 6),
        ("BUS", 7),
        ("FPE", 8),
        ("KILL", 9),
        ("USR1", 10),
        ("SEGV", 11),
        ("USR2", 12),
        ("PIPE", 13),
        ("ALRM", 14),
        ("TERM", 15),
        ("STKFLT", 16),
        ("CHLD", 17),
        ("CONT", 18),
        ("STOP", 19),
        ("TSTP", 20),
        ("TTIN", 21),
        ("TTOU", 22),
        ("URG", 23),
        ("XCPU", 24),
        ("XFSZ", 25),
        ("VTALRM", 26),
        ("PROF", 27),
        ("WINCH", 28),
        ("POLL", 29),
        ("PWR", 30),
        ("SYS", 31),
    ];

    /// `/proc`, or a fixture tree.
    struct ProcFs {
        root: PathBuf,
        /// Fixture: ticks are 100/s and signals are only logged.
        fixture: bool,
    }

    pub(super) fn system() -> &'static dyn ProcessSource {
        static S: std::sync::OnceLock<ProcFs> = std::sync::OnceLock::new();
        S.get_or_init(|| ProcFs {
            root: PathBuf::from("/proc"),
            fixture: false,
        })
    }

    pub(super) fn at(root: &Path) -> Box<dyn ProcessSource> {
        Box::new(ProcFs {
            root: root.to_path_buf(),
            fixture: true,
        })
    }

    fn other(e: procfs::ProcError) -> io::Error {
        use procfs::ProcError as P;
        match e {
            P::PermissionDenied(_) => io::Error::from(io::ErrorKind::PermissionDenied),
            P::NotFound(_) => io::Error::from(io::ErrorKind::NotFound),
            P::Io(e, _) => e,
            e => io::Error::other(e.to_string()),
        }
    }

    /// A process that went away while it was read.
    fn vanished(e: &procfs::ProcError) -> bool {
        matches!(
            e,
            procfs::ProcError::NotFound(_) | procfs::ProcError::Incomplete(_)
        )
    }

    /// The same, for a read of one of its files: gone before the open, or after it (ESRCH).
    fn gone(e: &io::Error) -> bool {
        e.kind() == io::ErrorKind::NotFound || e.raw_os_error() == Some(libc::ESRCH)
    }

    /// A `/proc` file into `buf` (cleared first) by plain reads. `read_to_end` first asks
    /// for the size (`statx` and `lseek`, which a `/proc` file answers with 0) and then
    /// grows from 32 bytes: ten calls for `/proc/stat`, where this makes one or two. A
    /// short read is the end: the files read here are the kernel's single-record files
    /// (`seq_file` `single_open`, and `cmdline`), which fill a read up to their end, as a
    /// regular file of a fixture does; killall5's stdio reads stop the same way.
    fn slurp(mut f: std::fs::File, buf: &mut Vec<u8>) -> io::Result<()> {
        use std::io::Read;
        buf.clear();
        let mut chunk = [0u8; 4096];
        loop {
            match f.read(&mut chunk) {
                Ok(0) => return Ok(()),
                Ok(n) if n < chunk.len() => {
                    buf.extend_from_slice(&chunk[..n]);
                    return Ok(());
                }
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }

    /// A file of the system's `/proc` (or the fixture's) as text.
    fn read_text(path: &Path) -> io::Result<String> {
        let mut buf = Vec::new();
        slurp(std::fs::File::open(path)?, &mut buf)?;
        String::from_utf8(buf).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }

    /// One file of a process's directory, opened through its pinned directory descriptor.
    fn load(p: &procfs::process::Process, name: &str, buf: &mut Vec<u8>) -> io::Result<()> {
        slurp(p.open_relative(name).map_err(other)?, buf)
    }

    /// `cmdline`'s words. Empty words are left out, as the procfs crate did before
    /// api-0.105; a word that is not UTF-8 is kept as its bytes (it made the whole command
    /// line empty before).
    fn cmdline_words(b: &[u8]) -> Vec<OsString> {
        use std::os::unix::ffi::OsStringExt;
        b.split(|&c| c == 0)
            .filter(|w| !w.is_empty())
            .map(|w| OsString::from_vec(w.to_vec()))
            .collect()
    }

    impl ProcFs {
        fn ticks(&self) -> u64 {
            if self.fixture {
                100
            } else {
                procfs::ticks_per_second()
            }
        }

        fn page(&self) -> u64 {
            if self.fixture {
                4096
            } else {
                procfs::page_size()
            }
        }

        /// One process; `Ok(None)` when it vanished while being read.
        fn read(&self, p: procfs::process::Process, want: Want) -> io::Result<Option<ProcInfo>> {
            use procfs::FromRead;
            let mut buf = Vec::with_capacity(4096);
            match load(&p, "stat", &mut buf) {
                Ok(()) => {}
                Err(e) if gone(&e) => return Ok(None),
                Err(e) => return Err(e),
            }
            let st = match procfs::process::Stat::from_read(&buf[..]) {
                Ok(s) => s,
                Err(e) if vanished(&e) => return Ok(None),
                Err(e) => return Err(other(e)),
            };
            let status = if want.lean {
                None
            } else {
                match load(&p, "status", &mut buf) {
                    Ok(()) => procfs::process::Status::from_read(&buf[..]).ok(),
                    Err(e) if gone(&e) => return Ok(None),
                    Err(_) => None,
                }
            };
            let args = match load(&p, "cmdline", &mut buf) {
                Ok(()) => cmdline_words(&buf),
                Err(_) => Vec::new(),
            };
            let (major, minor) = st.tty_nr();
            let ids = |f: fn(&procfs::process::Status) -> u32| status.as_ref().map(f).unwrap_or(0);
            Ok(Some(ProcInfo {
                pid: st.pid as u32,
                ppid: st.ppid as u32,
                pgid: st.pgrp as u32,
                sid: st.session as u32,
                tty: (st.tty_nr != 0).then_some((major as u32, minor as u32)),
                tpgid: st.tpgid.into(),
                flags: st.flags,
                processor: st.processor.and_then(|c| u32::try_from(c).ok()),
                policy: st.policy,
                locked: status.as_ref().and_then(|s| s.vmlck).unwrap_or(0) * 1024,
                uid: ids(|s| s.ruid),
                euid: ids(|s| s.euid),
                gid: ids(|s| s.rgid),
                egid: ids(|s| s.egid),
                state: st.state,
                nice: st.nice,
                priority: st.priority,
                threads: st.num_threads,
                vsz: st.vsize,
                // procps reads `VmRSS` (status); `stat`'s rss when there is no status
                rss: status
                    .as_ref()
                    .and_then(|s| s.vmrss)
                    .map_or(st.rss * self.page(), |k| k * 1024),
                start_ticks: st.starttime,
                cpu_ticks: st.utime + st.stime,
                comm: st.comm,
                args,
                exe: if want.exe { p.exe().ok() } else { None },
                cwd: if want.cwd { p.cwd().ok() } else { None },
                wchan: if want.wchan {
                    // "0" is what the kernel writes for a running task
                    p.wchan()
                        .ok()
                        .map(|w| if w == "0" { String::new() } else { w })
                } else {
                    None
                },
            }))
        }

        fn system_values(&self) -> io::Result<(i64, f64, u64)> {
            // `btime` of `stat(5)`: the one line needed, read as procps reads it
            let stat = read_text(&self.root.join("stat"))?;
            let btime = stat
                .lines()
                .find_map(|l| l.strip_prefix("btime ")?.trim().parse::<i64>().ok())
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "no btime in stat"))?;
            // `uptime(5)`'s first number, and `MemTotal` of `meminfo` (kB), as procps reads them
            let up = read_text(&self.root.join("uptime"))?;
            let uptime = up
                .split_whitespace()
                .next()
                .and_then(|u| u.parse::<f64>().ok())
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "bad uptime"))?;
            let mem = read_text(&self.root.join("meminfo"))?;
            let mem_total = mem
                .lines()
                .find_map(|l| {
                    l.strip_prefix("MemTotal:")?
                        .trim()
                        .strip_suffix("kB")?
                        .trim()
                        .parse::<u64>()
                        .ok()
                })
                .ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidData, "no MemTotal in meminfo")
                })?
                * 1024;
            Ok((btime, uptime, mem_total))
        }

        fn start_of(&self, pid: u32) -> Option<u64> {
            let p = procfs::process::Process::new_with_root(self.pinned_dir(pid)).ok()?;
            p.stat().ok().map(|s| s.starttime)
        }

        /// The directory a pin of `pid` reads: in a fixture, `reused/<pid>/` when the pid was
        /// reused after the snapshot (api-0.98), else `<pid>/`.
        fn pinned_dir(&self, pid: u32) -> PathBuf {
            let reused = self.root.join("reused").join(pid.to_string());
            if self.fixture && reused.is_dir() {
                return reused;
            }
            self.root.join(pid.to_string())
        }
    }

    impl ProcessSource for ProcFs {
        fn snapshot(&self, want: Want) -> io::Result<Snapshot> {
            let (boot_secs, uptime, mem_total) = if want.lean {
                (0, 0.0, 0)
            } else {
                self.system_values()?
            };
            let mut procs = Vec::new();
            let all = procfs::process::all_processes_with_root(&self.root).map_err(other)?;
            for p in all {
                let Ok(p) = p else { continue }; // vanished between readdir and open
                if let Some(i) = self.read(p, want)? {
                    procs.push(i);
                }
            }
            procs.sort_by_key(|p| p.pid);
            // a fixture may leave it out: Linux's default
            let pid_max = if want.lean {
                0
            } else {
                read_text(&self.root.join("sys/kernel/pid_max"))
                    .ok()
                    .and_then(|t| t.trim().parse().ok())
                    .unwrap_or(32_768)
            };
            Ok(Snapshot {
                procs,
                ticks: self.ticks(),
                boot_secs,
                uptime,
                mem_total,
                pid_max,
                page_size: self.page(),
            })
        }

        fn threads(&self, pid: u32, want: Want) -> io::Result<Option<Vec<ProcInfo>>> {
            let dir = self.root.join(pid.to_string()).join("task");
            let rd = match std::fs::read_dir(&dir) {
                Ok(rd) => rd,
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
                Err(e) => return Err(e),
            };
            let mut tids: Vec<u32> = rd
                .flatten()
                .filter_map(|e| e.file_name().to_str()?.parse().ok())
                .collect();
            tids.sort_unstable();
            let mut out = Vec::with_capacity(tids.len());
            for tid in tids {
                match procfs::process::Process::new_with_root(dir.join(tid.to_string())) {
                    Ok(p) => {
                        if let Some(i) = self.read(p, want)? {
                            out.push(i);
                        }
                    }
                    Err(e) if vanished(&e) => {}
                    Err(e) => return Err(other(e)),
                }
            }
            Ok(Some(out))
        }

        fn one(&self, pid: u32, want: Want) -> io::Result<Option<ProcInfo>> {
            match procfs::process::Process::new_with_root(self.root.join(pid.to_string())) {
                Ok(p) => self.read(p, want),
                Err(e) if vanished(&e) => Ok(None),
                Err(e) => Err(other(e)),
            }
        }

        fn self_pid(&self) -> Option<u32> {
            if self.fixture {
                return std::fs::read_link(self.root.join("self"))
                    .ok()?
                    .to_str()?
                    .parse()
                    .ok();
            }
            Some(std::process::id())
        }

        fn open(&self, pid: u32, want: Want) -> io::Result<Option<ProcHandle>> {
            if self.fixture {
                // the pid may have been reused between the snapshot and the pin
                let info = match procfs::process::Process::new_with_root(self.pinned_dir(pid)) {
                    Ok(p) => self.read(p, want)?,
                    Err(e) if vanished(&e) => None,
                    Err(e) => return Err(other(e)),
                };
                return Ok(info.map(|info| ProcHandle {
                    info,
                    pin: Pin::Fixture,
                }));
            }
            open_live(self, pid, want)
        }

        fn signal(&self, h: &ProcHandle, sig: i32) -> io::Result<Signalled> {
            match &h.pin {
                Pin::Fixture => {
                    let r = h.info.reference();
                    if self.start_of(r.pid) != Some(r.start_ticks) {
                        return Ok(Signalled::Gone);
                    }
                    let mut f = std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(self.root.join("signals"))?;
                    writeln!(f, "{} {} {sig}", r.pid, r.start_ticks)?;
                    Ok(Signalled::Sent)
                }
                Pin::Fd(fd) => send_pidfd(fd, sig),
                Pin::Kill => send_kill(self, &h.info.reference(), sig),
            }
        }

        fn sockstat(&self) -> io::Result<crate::net::SockStat> {
            let mut out = Vec::new();
            for (i, f) in ["net/sockstat", "net/sockstat6"].iter().enumerate() {
                let text = match std::fs::read_to_string(self.root.join(f)) {
                    Ok(t) => t,
                    Err(e) if i == 1 && e.kind() == io::ErrorKind::NotFound => break,
                    Err(e) => return Err(e),
                };
                out.extend(crate::net::parse_sockstat(&text));
            }
            Ok(out)
        }

        fn read_file(&self, rel: &Path) -> io::Result<Vec<u8>> {
            use std::io::Read;
            let f = std::fs::File::open(self.root.join(super::proc_rel(rel)?))?;
            // to the end: `maps` and `/proc/sys` files come a page per read. Room for a whole
            // page from the first read: `read_to_end` on an empty Vec starts with a 32-byte
            // probe, and some `/proc/sys` handlers (`dev/cdrom/info`) answer the read after a
            // short one with end-of-file (sysctl review round 1).
            let mut buf = Vec::with_capacity(64 * 1024);
            f.take(super::PROC_FILE_MAX as u64 + 1)
                .read_to_end(&mut buf)?;
            if buf.len() > super::PROC_FILE_MAX {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("/proc/{} is larger than 16 MiB", rel.display()),
                ));
            }
            Ok(buf)
        }

        fn list_dir(&self, rel: &Path) -> io::Result<Vec<(OsString, bool)>> {
            let mut out = Vec::new();
            for e in std::fs::read_dir(self.root.join(super::proc_rel(rel)?))? {
                let e = e?;
                out.push((e.file_name(), e.file_type()?.is_dir()));
            }
            out.sort();
            Ok(out)
        }

        fn socket_owners(&self) -> io::Result<Vec<crate::net::SockOwner>> {
            let mut out = Vec::new();
            let all = procfs::process::all_processes_with_root(&self.root).map_err(other)?;
            for p in all {
                let Ok(p) = p else { continue };
                let Ok(fds) = p.fd() else { continue }; // vanished, or another user's
                let comm = match p.stat() {
                    Ok(st) => st.comm,
                    Err(_) => continue,
                };
                let mut mine: Vec<(u32, u64)> = fds
                    .flatten()
                    .filter_map(|f| match f.target {
                        procfs::process::FDTarget::Socket(ino) => Some((f.fd as u32, ino)),
                        _ => None,
                    })
                    .collect();
                mine.sort_unstable();
                for (fd, inode) in mine {
                    out.push(crate::net::SockOwner {
                        inode,
                        pid: p.pid as u32,
                        comm: comm.clone(),
                        fd: Some(fd),
                    });
                }
            }
            out.sort_by_key(|o| (o.pid, o.fd));
            Ok(out)
        }
    }

    /// How a [`ProcHandle`] holds its process.
    pub(crate) enum Pin {
        /// A pidfd (Linux 5.3+): it names this process until it is closed, whatever the
        /// pid comes to name.
        Fd(std::os::fd::OwnedFd),
        /// No pidfds (`ENOSYS`): `kill(2)` after the start time is compared again, which
        /// leaves a window of a few microseconds.
        Kill,
        Fixture,
    }

    /// Whether the pidfd's process has exited (its pidfd polls readable then).
    fn exited(fd: &std::os::fd::OwnedFd) -> io::Result<bool> {
        use rustix::event::{PollFd, PollFlags, Timespec, poll};
        let mut fds = [PollFd::new(fd, PollFlags::IN)];
        let zero = Timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        let n = poll(&mut fds, Some(&zero))?;
        Ok(n > 0)
    }

    /// Pin, read, then check the pinned process is still alive: if it is, the pid has not
    /// been reused, so what was read is that process.
    fn open_live(fs: &ProcFs, pid: u32, want: Want) -> io::Result<Option<ProcHandle>> {
        use rustix::process::{Pid, PidfdFlags, pidfd_open};
        let Some(p) = i32::try_from(pid).ok().and_then(Pid::from_raw) else {
            return Ok(None);
        };
        let pin = match pidfd_open(p, PidfdFlags::empty()) {
            Ok(fd) => Pin::Fd(fd),
            Err(rustix::io::Errno::SRCH) => return Ok(None),
            Err(rustix::io::Errno::NOSYS) => Pin::Kill,
            Err(e) => return Err(e.into()),
        };
        let Some(info) = fs.one(pid, want)? else {
            return Ok(None);
        };
        if let Pin::Fd(fd) = &pin
            && exited(fd)?
        {
            return Ok(None);
        }
        Ok(Some(ProcHandle { info, pin }))
    }

    fn send_pidfd(fd: &std::os::fd::OwnedFd, sig: i32) -> io::Result<Signalled> {
        use rustix::process::{Signal, pidfd_send_signal};
        if sig == 0 {
            return Ok(if exited(fd)? {
                Signalled::Gone
            } else {
                Signalled::Sent
            });
        }
        let Some(s) = Signal::from_named_raw(sig) else {
            return Err(io::Error::from(io::ErrorKind::InvalidInput));
        };
        match pidfd_send_signal(fd, s) {
            Ok(()) => Ok(Signalled::Sent),
            Err(rustix::io::Errno::SRCH) => Ok(Signalled::Gone),
            Err(e) => Err(e.into()),
        }
    }

    fn send_kill(fs: &ProcFs, r: &ProcRef, sig: i32) -> io::Result<Signalled> {
        if fs.start_of(r.pid) != Some(r.start_ticks) {
            return Ok(Signalled::Gone);
        }
        let s = if sig == 0 {
            None
        } else {
            Some(nix::sys::signal::Signal::try_from(sig).map_err(io::Error::from)?)
        };
        match nix::sys::signal::kill(nix::unistd::Pid::from_raw(r.pid as i32), s) {
            Ok(()) => Ok(Signalled::Sent),
            Err(nix::errno::Errno::ESRCH) => Ok(Signalled::Gone),
            Err(e) => Err(io::Error::from(e)),
        }
    }
}

#[cfg(target_os = "macos")]
#[path = "process_mac.rs"]
mod imp_proc;
#[cfg(target_os = "macos")]
pub(crate) use imp_proc::{all_pids, comm_of, cpu_ns, uid_of};

#[cfg(windows)]
#[path = "process_win.rs"]
mod imp_proc;
#[cfg(windows)]
pub use imp_proc::has_no_console;
#[cfg(windows)]
pub(crate) use imp_proc::{physical_memory, user_of};

#[cfg(not(any(
    target_os = "linux",
    target_os = "android",
    target_os = "macos",
    windows
)))]
mod imp_proc {
    use super::*;

    /// POSIX's numbers that every platform shares; the rest differ and come with each
    /// platform's source.
    pub(super) const SIGNALS: &[(&str, i32)] = &[
        ("HUP", 1),
        ("INT", 2),
        ("QUIT", 3),
        ("ABRT", 6),
        ("KILL", 9),
        ("ALRM", 14),
        ("TERM", 15),
    ];

    struct Unsupported;

    fn unsupported() -> io::Error {
        io::Error::new(
            io::ErrorKind::Unsupported,
            format!("processes are not supported on {} yet", crate::OS),
        )
    }

    impl ProcessSource for Unsupported {
        fn snapshot(&self, _: Want) -> io::Result<Snapshot> {
            Err(unsupported())
        }
        fn one(&self, _: u32, _: Want) -> io::Result<Option<ProcInfo>> {
            Err(unsupported())
        }
        fn threads(&self, _: u32, _: Want) -> io::Result<Option<Vec<ProcInfo>>> {
            Err(unsupported())
        }
        fn self_pid(&self) -> Option<u32> {
            Some(std::process::id())
        }
        fn open(&self, _: u32, _: Want) -> io::Result<Option<ProcHandle>> {
            Err(unsupported())
        }
        fn signal(&self, _: &ProcHandle, _: i32) -> io::Result<Signalled> {
            Err(unsupported())
        }
        fn socket_owners(&self) -> io::Result<Vec<crate::net::SockOwner>> {
            Err(unsupported())
        }
        fn sockstat(&self) -> io::Result<crate::net::SockStat> {
            Err(unsupported())
        }
        fn read_file(&self, _: &Path) -> io::Result<Vec<u8>> {
            Err(unsupported())
        }
        fn list_dir(&self, _: &Path) -> io::Result<Vec<(OsString, bool)>> {
            Err(unsupported())
        }
    }

    /// Nothing is ever pinned here.
    pub(crate) enum Pin {}

    pub(super) fn system() -> &'static dyn ProcessSource {
        &Unsupported
    }

    pub(super) fn at(_: &Path) -> Box<dyn ProcessSource> {
        Box::new(Unsupported)
    }
}

#[cfg(all(test, any(target_os = "linux", target_os = "android")))]
mod thread_tests {
    use super::*;

    /// api-0.114: this process's threads, a named one among them, its id not the pid.
    #[test]
    fn threads_of_this_process_with_their_names() {
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<()>();
        let h = std::thread::Builder::new()
            .name("u probe".into())
            .spawn(move || {
                ready_tx.send(()).unwrap();
                let _ = rx.recv();
            })
            .unwrap();
        ready_rx.recv().unwrap();
        let me = std::process::id();
        let ts = process_source()
            .threads(me, Want::default())
            .unwrap()
            .expect("this process exists");
        assert!(ts.len() >= 2, "{ts:?}");
        assert!(
            ts.windows(2).all(|w| w[0].pid < w[1].pid),
            "in thread-id order"
        );
        assert!(
            ts.iter().any(|t| t.pid == me),
            "the main thread's id is the pid"
        );
        let named = ts
            .iter()
            .find(|t| t.comm == "u probe")
            .expect("the named thread");
        assert_ne!(named.pid, me);
        assert!(
            process_source()
                .threads(u32::MAX - 1, Want::default())
                .unwrap()
                .is_none()
        );
        tx.send(()).unwrap();
        h.join().unwrap();
    }
}
