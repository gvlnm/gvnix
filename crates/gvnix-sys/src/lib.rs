//! Platform services (02 §11). Only this crate and each applet's `src/platform/` may contain
//! `#[cfg(target_os/unix/windows)]` or `std::os::*`. Everything else asks [`Sys`].
//!
//! The pilot implements Unix (Linux and macOS share one implementation); every other target
//! gets [`unsupported`] versions that compile and return `Unsupported` errors.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

mod accounts;
#[cfg(windows)]
mod cert_win;
pub mod children;
#[cfg(windows)]
pub use cert_win::check_server;
#[cfg(windows)]
mod console_win;
#[cfg(windows)]
mod desktop_win;
#[cfg(windows)]
pub use console_win::{RawConsole, survive_ctrl_c};
#[cfg(windows)]
pub use desktop_win::{
    Leash, NoEcho, end_with_us, host_name, keep_from_children, open_for_user, peer_hung_up,
};
#[cfg(windows)]
pub use process::has_no_console;
#[cfg(unix)]
pub use unix::{EndSignals, end_by_signal};
mod fstype;
pub mod net;
mod process;
mod share;
pub use share::{CpuMember, CpuShare};
pub mod term;
mod trash;
pub use fstype::fs_type_name;
pub use process::{
    ProcHandle, ProcInfo, ProcRef, ProcessSource, Signalled, Snapshot, Want, process_source,
    process_source_at, signal_name, signal_number, signals,
};
pub use trash::{TRASH_NAME, TrashRoom, delete_file, trash, trash_folder, trash_room};
mod watch;
pub use accounts::{
    GroupEntry, MountEntry, Passwd, ProcessIds, grouplist, mount_for_path, parse_group,
    parse_mountinfo, parse_passwd,
};
pub use watch::{WatchEvent, WatchId, WatchOn, Watcher};

cfg_if::cfg_if! {
    if #[cfg(unix)] {
        mod canon_unix;
        mod unix;
        use unix as imp;
    } else {
        mod unsupported;
        #[cfg(windows)]
        mod disks_win;
        #[cfg(windows)]
        mod windows;
        use unsupported as imp;
    }
}

/// The OS this binary was built for, for messages (`RunError::unsupported`).
pub const OS: &str = std::env::consts::OS;

/// File kinds, named as in the shared `kind` field (04 §3.1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FileKind {
    #[default]
    File,
    Dir,
    Symlink,
    Fifo,
    Socket,
    Block,
    Char,
    Other,
}

impl FileKind {
    pub fn name(self) -> &'static str {
        match self {
            FileKind::File => "file",
            FileKind::Dir => "dir",
            FileKind::Symlink => "symlink",
            FileKind::Fifo => "fifo",
            FileKind::Socket => "socket",
            FileKind::Block => "block",
            FileKind::Char => "char",
            FileKind::Other => "other",
        }
    }
}

/// File metadata. Fields a platform can't provide are `None`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileMeta {
    pub kind: FileKind,
    pub size: u64,
    pub mode: Option<u32>,
    pub uid: Option<u32>,
    pub gid: Option<u32>,
    pub nlink: Option<u64>,
    pub inode: Option<u64>,
    pub dev: Option<u64>,
    /// Nanoseconds since the Unix epoch.
    pub atime: Option<i64>,
    pub mtime: Option<i64>,
    pub ctime: Option<i64>,
    pub btime: Option<i64>,
    /// Allocated space in 512-byte units (`st_blocks`), UNIX.
    pub blocks: Option<u64>,
    /// The device a block or character special file stands for (`st_rdev`), UNIX.
    pub rdev: Option<u64>,
    /// The preferred I/O block size (`st_blksize`), UNIX. Split [`dev`](Self::dev) and
    /// [`rdev`](Self::rdev) with [`dev_major`]/[`dev_minor`].
    pub blksize: Option<u64>,
}

impl FileMeta {
    /// `(dev, inode)` when the platform has them: the identity of the file.
    pub fn identity(&self) -> Option<(u64, u64)> {
        Some((self.dev?, self.inode?))
    }
}

/// File-system statistics (`df`, `stat -f`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FsStats {
    /// The fundamental block size (`f_frsize`, or `f_bsize` when that is 0): the unit of
    /// `blocks*` (GNU `stat -f %S`).
    pub block_size: u64,
    pub blocks: u64,
    pub blocks_free: u64,
    pub blocks_avail: u64,
    pub files: u64,
    pub files_free: u64,
    /// The optimal transfer size (`f_bsize`, GNU `stat -f %s`).
    pub io_size: u64,
    /// The file-system id as GNU's `stat -f %i` prints it: on Linux `f_fsid`'s two 32-bit
    /// words as `(val[0] << 32) | val[1]`; the integer `f_fsid` elsewhere. `None` if unknown.
    pub fsid: Option<u64>,
    /// The longest file name (`f_namelen` / `f_namemax`, GNU `%l`).
    pub name_max: Option<u64>,
    /// The file-system type's magic number (`f_type`, GNU `%t`); Linux and Android only.
    /// [`fs_type_name`] gives GNU's name for it.
    pub fs_type: Option<u64>,
    /// macOS (api-0.147) and Windows: where the file system is mounted (`f_mntonname`). On macOS `/` is
    /// firmlinked to the Data volume, so a home folder stats with `/`'s device and a walk up the
    /// path stops at `/`; `df` asks this first. On Windows the volume's root (`C:\`). `None`
    /// elsewhere.
    pub mount_point: Option<Vec<u8>>,
}

/// What `uname(2)` reports. Byte strings, as the kernel gives them (never re-encoded).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UtsName {
    pub sysname: Vec<u8>,
    pub nodename: Vec<u8>,
    pub release: Vec<u8>,
    pub version: Vec<u8>,
    pub machine: Vec<u8>,
}

/// The permission [`Sys::access`] asks about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Read,
    Write,
    Exec,
}

/// The signal that ended a child process, where the platform has signals.
pub fn exit_signal(st: &std::process::ExitStatus) -> Option<i32> {
    imp::exit_signal(st)
}

/// One of the process's standard streams.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stream {
    Stdin,
    Stdout,
    Stderr,
}

/// Platform services used by the core and by applets (through `ctx.sys()`).
pub trait Sys: Send + Sync {
    fn metadata(&self, p: &Path, follow: bool) -> io::Result<FileMeta>;
    /// Metadata of an open file.
    fn file_metadata(&self, f: &File) -> io::Result<FileMeta>;
    fn user_name(&self, uid: u32) -> Option<String>;
    fn group_name(&self, gid: u32) -> Option<String>;
    /// The uid of a user name (`find -user NAME`, `chown NAME`); `None` when unknown.
    fn user_id(&self, _name: &str) -> Option<u32> {
        None
    }
    /// The gid of a group name; `None` when unknown.
    fn group_id(&self, _name: &str) -> Option<u32> {
        None
    }
    /// `access(2)` with the real ids, as GNU `find -readable/-writable/-executable`:
    /// `Ok(())` when allowed.
    fn access(&self, _p: &Path, _a: Access) -> io::Result<()> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
    fn is_terminal(&self, s: Stream) -> bool;
    /// `(dev, inode)` of a standard stream (for `cat`'s "input file is output file").
    fn stream_identity(&self, s: Stream) -> Option<(u64, u64)>;
    /// Whether a standard stream is open for appending (`>>`).
    fn stream_is_append(&self, s: Stream) -> bool;
    /// Nanoseconds since the Unix epoch (the core's clock; applets use `ctx.now()`).
    fn now_ns(&self) -> i64;
    fn umask(&self) -> u32;
    /// Whether the reader of a standard output stream has gone away (a pipe whose read end
    /// is closed, a hung-up socket or terminal), checked without writing and without
    /// blocking, as GNU's `iopoll` does for `tail -f`. `false` when it cannot tell.
    fn stream_reader_gone(&self, _s: Stream) -> bool {
        false
    }
    /// Whether process `pid` exists (`kill(pid, 0)`: `EPERM` counts as alive, as in GNU
    /// `tail --pid`). `None` where the platform cannot tell.
    fn pid_alive(&self, _pid: u32) -> Option<bool> {
        None
    }
    /// `uname(2)`. Applets call `RunCtx::uname()`, which also honours the test fake.
    fn uname(&self) -> io::Result<UtsName> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
    /// The process's real and effective ids and `getgroups(2)`. Applets call
    /// `RunCtx::process_ids()`, which honours the test fake.
    fn process_ids(&self) -> io::Result<ProcessIds> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
    /// `getpwuid(3)`; `None` when unknown. Applets call `RunCtx::passwd_by_uid()`.
    fn passwd_by_uid(&self, _uid: u32) -> Option<Passwd> {
        None
    }
    /// `getpwnam(3)`; `None` when unknown.
    fn passwd_by_name(&self, _name: &str) -> Option<Passwd> {
        None
    }
    /// `getgrgid(3)`; `None` when unknown.
    fn group_by_gid(&self, _gid: u32) -> Option<GroupEntry> {
        None
    }
    /// `getgrnam(3)`; `None` when unknown.
    fn group_by_name(&self, _name: &str) -> Option<GroupEntry> {
        None
    }
    /// `getgrouplist(3)`: the groups of user `name` whose login group is `gid` (`gid`
    /// first). `None` where the platform cannot tell.
    fn user_groups(&self, _name: &str, _gid: u32) -> Option<Vec<u32>> {
        None
    }
    /// `ttyname(3)` of a standard stream (api-0.122, `tty`): `Ok(None)` when it is not a
    /// terminal. Applets call `RunCtx::stdin_tty_name()`.
    fn tty_name(&self, _s: Stream) -> io::Result<Option<Vec<u8>>> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
    /// `gethostid(3)` as glibc computes it (api-0.122, `hostid`): the 4 bytes of
    /// `/etc/hostid` in native order, else the host name's first IPv4 address with its
    /// 16-bit halves swapped, else 0. Applets call `RunCtx::host_id()`.
    fn host_id(&self) -> io::Result<u32> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
    /// The audit login uid, `/proc/self/loginuid` (api-0.122, `logname`): `Ok(None)` when it
    /// is unset (`4294967295`, a process not started by a login). glibc's `getlogin` reads
    /// the same file first. Applets call `RunCtx::login_uid()`.
    fn login_uid(&self) -> io::Result<Option<u32>> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
    /// The mount table (`/proc/self/mountinfo` on Linux), in kernel order; on Windows its drive
    /// letters. `Unsupported` where there is none. Applets call `RunCtx::mounts()`.
    fn mounts(&self) -> io::Result<Vec<MountEntry>> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
}

/// The implementation for this platform.
pub fn sys() -> &'static dyn Sys {
    static S: imp::PlatformSys = imp::PlatformSys;
    &S
}

/// The symbolic errno of an I/O error (`ENOENT`, `EACCES`, …), if known.
pub fn errno_name(e: &io::Error) -> Option<&'static str> {
    if let Some(n) = e.raw_os_error()
        && let Some(s) = imp::errno_name(n)
    {
        return Some(s);
    }
    use io::ErrorKind as K;
    Some(match e.kind() {
        K::NotFound => "ENOENT",
        K::PermissionDenied => "EACCES",
        K::AlreadyExists => "EEXIST",
        K::BrokenPipe => "EPIPE",
        K::IsADirectory => "EISDIR",
        K::NotADirectory => "ENOTDIR",
        K::DirectoryNotEmpty => "ENOTEMPTY",
        K::InvalidInput => "EINVAL",
        K::Interrupted => "EINTR",
        K::ReadOnlyFilesystem => "EROFS",
        K::StorageFull => "ENOSPC",
        K::Unsupported => "ENOTSUP",
        _ => return None,
    })
}

/// Linux error numbers on every system (api-0.155), for code that compares them. On Unix both
/// functions pass the number through. Windows numbers its errors otherwise (17 is "another
/// drive" there and `EEXIST` on Linux): `errno` translates what the system said, and
/// `from_errno` makes the Windows error that says the same, so that its text and its
/// `ErrorKind` are right. An error without a Linux number keeps its own, moved out of the way.
pub trait ErrnoExt {
    /// `raw_os_error()`, as the number the platform's `errno.h` (on Windows: Linux's) has.
    fn errno(&self) -> Option<i32>;
    /// `from_raw_os_error()` for such a number.
    fn from_errno(n: i32) -> io::Error;
}

impl ErrnoExt for io::Error {
    fn errno(&self) -> Option<i32> {
        #[cfg(windows)]
        return self.raw_os_error().map(windows::to_errno);
        #[cfg(not(windows))]
        self.raw_os_error()
    }

    fn from_errno(n: i32) -> io::Error {
        #[cfg(windows)]
        let n = windows::of_errno(n);
        io::Error::from_raw_os_error(n)
    }
}

/// `rename(2)`, on every system (api-0.155): on Windows also when both names are one file.
pub fn rename(from: &std::path::Path, to: &std::path::Path) -> io::Result<()> {
    #[cfg(windows)]
    return windows::rename(from, to);
    #[cfg(not(windows))]
    std::fs::rename(from, to)
}

/// Where temporary files go when `$TMPDIR` does not say: `/tmp`; on Windows the user's own
/// folder (`%TMP%`, `%TEMP%`).
pub fn default_tmp_dir() -> std::path::PathBuf {
    if cfg!(windows) {
        std::env::temp_dir()
    } else {
        "/tmp".into()
    }
}

/// The GNU wording of an I/O error: `strerror` text without Rust's ` (os error N)` suffix.
/// On Linux the text is glibc's for every errno ([`glibc_strerror`]), whatever libc gvnix
/// was linked with: the arm64 image is a musl build, and musl words them differently
/// ("Symbolic link loop" for "Too many levels of symbolic links"; 2026-12-10).
pub fn error_text(e: &io::Error) -> String {
    #[cfg(target_os = "linux")]
    if let Some(n) = e.raw_os_error() {
        return glibc_strerror(n);
    }
    // the same words, where Linux has a number for it
    #[cfg(windows)]
    if let Some(n) = e.errno()
        && n < windows::OTHER
    {
        return glibc_strerror(n);
    }
    let s = match e.raw_os_error() {
        Some(n) => io::Error::from_raw_os_error(n).to_string(),
        None => e.to_string(),
    };
    #[cfg(target_os = "linux")]
    if let Some(t) = glibc_lookup_text(&s) {
        return t;
    }
    match s.rfind(" (os error ") {
        Some(i) => s[..i].to_string(),
        None => s,
    }
}

/// std's resolver error (`failed to lookup address information: <gai_strerror>`) with
/// musl's `gai_strerror` words replaced by glibc's (`Name does not resolve` → `Name or
/// service not known`, what iputils and GNU tools print); `None` for any other message.
#[cfg(target_os = "linux")]
fn glibc_lookup_text(s: &str) -> Option<String> {
    const P: &str = "failed to lookup address information: ";
    let rest = s.strip_prefix(P)?;
    let glibc = match rest {
        "Invalid flags" => "Bad value for ai_flags",
        "Name does not resolve" => "Name or service not known",
        "Try again" => "Temporary failure in name resolution",
        "Non-recoverable error" => "Non-recoverable failure in name resolution",
        "Unrecognized address family or invalid length" => "ai_family not supported",
        "Unrecognized socket type" => "ai_socktype not supported",
        "Unrecognized service" => "Servname not supported for ai_socktype",
        "Out of memory" => "Memory allocation failure",
        "Overflow" => "Result too large for supplied buffer",
        _ => return None,
    };
    Some(format!("{P}{glibc}"))
}

/// glibc 2.39's `strerror(n)` on Linux (generated from it on 2026-12-10; the errno numbers
/// are the kernel's generic ones, the same on x86-64 and arm64). Numbers the kernel does not
/// use read "Unknown error N", as glibc's do.
#[cfg(any(target_os = "linux", windows))]
pub fn glibc_strerror(n: i32) -> String {
    let s = match n {
        0 => "Success",
        1 => "Operation not permitted",
        2 => "No such file or directory",
        3 => "No such process",
        4 => "Interrupted system call",
        5 => "Input/output error",
        6 => "No such device or address",
        7 => "Argument list too long",
        8 => "Exec format error",
        9 => "Bad file descriptor",
        10 => "No child processes",
        11 => "Resource temporarily unavailable",
        12 => "Cannot allocate memory",
        13 => "Permission denied",
        14 => "Bad address",
        15 => "Block device required",
        16 => "Device or resource busy",
        17 => "File exists",
        18 => "Invalid cross-device link",
        19 => "No such device",
        20 => "Not a directory",
        21 => "Is a directory",
        22 => "Invalid argument",
        23 => "Too many open files in system",
        24 => "Too many open files",
        25 => "Inappropriate ioctl for device",
        26 => "Text file busy",
        27 => "File too large",
        28 => "No space left on device",
        29 => "Illegal seek",
        30 => "Read-only file system",
        31 => "Too many links",
        32 => "Broken pipe",
        33 => "Numerical argument out of domain",
        34 => "Numerical result out of range",
        35 => "Resource deadlock avoided",
        36 => "File name too long",
        37 => "No locks available",
        38 => "Function not implemented",
        39 => "Directory not empty",
        40 => "Too many levels of symbolic links",
        42 => "No message of desired type",
        43 => "Identifier removed",
        44 => "Channel number out of range",
        45 => "Level 2 not synchronized",
        46 => "Level 3 halted",
        47 => "Level 3 reset",
        48 => "Link number out of range",
        49 => "Protocol driver not attached",
        50 => "No CSI structure available",
        51 => "Level 2 halted",
        52 => "Invalid exchange",
        53 => "Invalid request descriptor",
        54 => "Exchange full",
        55 => "No anode",
        56 => "Invalid request code",
        57 => "Invalid slot",
        59 => "Bad font file format",
        60 => "Device not a stream",
        61 => "No data available",
        62 => "Timer expired",
        63 => "Out of streams resources",
        64 => "Machine is not on the network",
        65 => "Package not installed",
        66 => "Object is remote",
        67 => "Link has been severed",
        68 => "Advertise error",
        69 => "Srmount error",
        70 => "Communication error on send",
        71 => "Protocol error",
        72 => "Multihop attempted",
        73 => "RFS specific error",
        74 => "Bad message",
        75 => "Value too large for defined data type",
        76 => "Name not unique on network",
        77 => "File descriptor in bad state",
        78 => "Remote address changed",
        79 => "Can not access a needed shared library",
        80 => "Accessing a corrupted shared library",
        81 => ".lib section in a.out corrupted",
        82 => "Attempting to link in too many shared libraries",
        83 => "Cannot exec a shared library directly",
        84 => "Invalid or incomplete multibyte or wide character",
        85 => "Interrupted system call should be restarted",
        86 => "Streams pipe error",
        87 => "Too many users",
        88 => "Socket operation on non-socket",
        89 => "Destination address required",
        90 => "Message too long",
        91 => "Protocol wrong type for socket",
        92 => "Protocol not available",
        93 => "Protocol not supported",
        94 => "Socket type not supported",
        95 => "Operation not supported",
        96 => "Protocol family not supported",
        97 => "Address family not supported by protocol",
        98 => "Address already in use",
        99 => "Cannot assign requested address",
        100 => "Network is down",
        101 => "Network is unreachable",
        102 => "Network dropped connection on reset",
        103 => "Software caused connection abort",
        104 => "Connection reset by peer",
        105 => "No buffer space available",
        106 => "Transport endpoint is already connected",
        107 => "Transport endpoint is not connected",
        108 => "Cannot send after transport endpoint shutdown",
        109 => "Too many references: cannot splice",
        110 => "Connection timed out",
        111 => "Connection refused",
        112 => "Host is down",
        113 => "No route to host",
        114 => "Operation already in progress",
        115 => "Operation now in progress",
        116 => "Stale file handle",
        117 => "Structure needs cleaning",
        118 => "Not a XENIX named type file",
        119 => "No XENIX semaphores available",
        120 => "Is a named type file",
        121 => "Remote I/O error",
        122 => "Disk quota exceeded",
        123 => "No medium found",
        124 => "Wrong medium type",
        125 => "Operation canceled",
        126 => "Required key not available",
        127 => "Key has expired",
        128 => "Key has been revoked",
        129 => "Key was rejected by service",
        130 => "Owner died",
        131 => "State not recoverable",
        132 => "Operation not possible due to RF-kill",
        133 => "Memory page has hardware error",
        _ => return format!("Unknown error {n}"),
    };
    s.to_string()
}

/// Sets `flag` on SIGINT (Ctrl-C) instead of terminating the process. Stages poll the flag
/// (`ctx.cancelled()`); the runner enforces the deadline.
pub fn on_interrupt(flag: Arc<AtomicBool>) -> io::Result<()> {
    imp::on_interrupt(flag)
}

/// Sets `flag` on SIGINT and SIGTERM instead of terminating the process (api-0.135, F34): a
/// long-running applet (`retry` watching) then ends its own way, writing its last row and
/// closing its ports politely, so an MQTT will is not published when a pod is merely
/// deleted. Children are still sent the signal. [`stop_signal`] says which one came. On
/// Windows nothing changes (Ctrl-C ends the process).
pub fn on_stop_signals(flag: Arc<AtomicBool>) -> io::Result<()> {
    imp::on_stop_signals(flag)
}

/// As [`on_stop_signals`], for a command that only has to clean up (an unfinished file)
/// before it ends (api-0.169): SIGHUP as well, and a signal that is ignored stays ignored, so
/// `nohup` and a shell's background jobs work as they do with other programs.
pub fn on_end_signals(flag: Arc<AtomicBool>) -> io::Result<()> {
    imp::on_end_signals(flag)
}

/// The signal number [`on_stop_signals`] or [`on_end_signals`] caught last (2 for SIGINT, 15
/// for SIGTERM, 1 for SIGHUP).
pub fn stop_signal() -> Option<i32> {
    imp::stop_signal()
}

/// Kind of symbolic link (Windows distinguishes file and directory links).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkKind {
    File,
    Dir,
}

pub fn symlink(target: &Path, link: &Path, kind: LinkKind) -> io::Result<()> {
    imp::symlink(target, link, kind)
}

pub fn set_mode(p: &Path, mode: u32, follow: bool) -> io::Result<()> {
    imp::set_mode(p, mode, follow)
}

pub fn set_owner(p: &Path, uid: Option<u32>, gid: Option<u32>, follow: bool) -> io::Result<()> {
    imp::set_owner(p, uid, gid, follow)
}

/// Sets access/modification times (ns since the epoch); `None` leaves a time unchanged.
pub fn set_times(p: &Path, atime: Option<i64>, mtime: Option<i64>, follow: bool) -> io::Result<()> {
    imp::set_times(p, atime.into(), mtime.into(), follow)
}

/// One of the two times [`set_times_to`] sets (api-0.91, touch's review).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetTime {
    /// Left as it is (`UTIME_OMIT`).
    Keep,
    /// The system's current time (`UTIME_NOW`). Unlike an explicit instant, which needs the
    /// file's owner (or privilege), "now" for both times needs only write permission, so
    /// GNU `touch f` works on a file the caller may write but does not own.
    Now,
    /// Seconds since the epoch and nanoseconds (`0..1e9`): any year `time_t` holds, past
    /// i64 nanoseconds' 2262 (`touch -t 999912312359`; the file system may clamp it, ext4
    /// to 2446, as for GNU).
    At { secs: i64, nanos: u32 },
}

impl SetTime {
    /// An instant in nanoseconds since the epoch.
    pub fn at_nanos(ns: i64) -> SetTime {
        SetTime::At {
            secs: ns.div_euclid(1_000_000_000),
            nanos: ns.rem_euclid(1_000_000_000) as u32,
        }
    }
}

impl From<Option<i64>> for SetTime {
    fn from(t: Option<i64>) -> SetTime {
        t.map_or(SetTime::Keep, SetTime::at_nanos)
    }
}

/// [`set_times`] with "now" as a choice for either time (api-0.91).
pub fn set_times_to(p: &Path, atime: SetTime, mtime: SetTime, follow: bool) -> io::Result<()> {
    imp::set_times(p, atime, mtime, follow)
}

/// A file of the system's `/etc`: on Windows, which has `hosts`, `services` and a few others of
/// them, `%SystemRoot%\System32\drivers\etc\NAME`.
pub fn etc_file(name: &str) -> PathBuf {
    #[cfg(windows)]
    {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        Path::new(&root).join(r"System32\drivers\etc").join(name)
    }
    #[cfg(not(windows))]
    Path::new("/etc").join(name)
}

/// What to put between a directory, as it is written, and a name in it: nothing when it ends with
/// a separator, else `/`. On Windows, a directory written with `\` goes on with `\`: the last
/// separator in it counts (api-0.160).
pub fn joint(dir: &[u8]) -> &'static str {
    match dir.iter().rposition(|&b| std::path::is_separator(b.into())) {
        Some(i) if i + 1 == dir.len() => "",
        Some(i) if dir[i] == b'\\' => "\\",
        _ => "/",
    }
}

/// `path` with `/` alone between its parts, to compare with a pattern, in which `\` is an escape
/// (api-0.160). Only Windows has another separator.
pub fn slashes(path: &[u8]) -> std::borrow::Cow<'_, [u8]> {
    if std::path::MAIN_SEPARATOR == '/' || !path.contains(&b'\\') {
        return path.into();
    }
    let one = |&b: &u8| if b == b'\\' { b'/' } else { b };
    path.iter().map(one).collect::<Vec<u8>>().into()
}

/// The size of the terminal a standard stream is, `(columns, rows)` (`TIOCGWINSZ`;
/// api-0.129): `None` when it is not a terminal or the platform cannot tell. Either value may
/// be 0 (a terminal whose size was never set); callers apply their tool's rule (GNU `ls`
/// wants columns > 0, procps both > 0).
pub fn terminal_size(s: Stream) -> Option<(u16, u16)> {
    imp::terminal_size(s)
}

/// A new file in directory `dir` that **never has a name** (`O_TMPFILE`, Linux; api-0.128):
/// nothing can be left behind, not even by a signal arriving at any instant. Returns the
/// read-write descriptor and a second, read-only open of the same file with its own offset
/// (through `/proc/self/fd`), so one thread can read while another writes. `Ok(None)` where
/// that is not available (another platform, a file system without `O_TMPFILE`, no `/proc`):
/// the caller makes a named file and removes its name.
pub fn open_tmpfile(dir: &Path, mode: u32) -> io::Result<Option<(File, File)>> {
    imp::open_tmpfile(dir, mode)
}

/// Opens `p` for reading, refusing a symbolic link as the last component (`O_NOFOLLOW`:
/// `ELOOP`). On a platform without it the link is refused after an `lstat`.
pub fn open_read_nofollow(p: &Path) -> io::Result<File> {
    imp::open_read_nofollow(p)
}

/// Opens `p`, which was a plain file a moment ago, for reading (api-0.172): when a FIFO took its
/// name, this does not wait for somebody to write into it (`O_NONBLOCK`, without an effect on
/// files). The caller looks at the kind of what it got.
pub fn open_read_ready(p: &Path, follow: bool) -> io::Result<File> {
    imp::open_read_ready(p, follow)
}

/// Waits up to `ms` milliseconds until a read of `f` would not wait (api-0.172): data, the end or
/// an error is there. `true` at once where that cannot be asked (Windows).
pub fn wait_readable(f: &File, ms: i32) -> bool {
    imp::wait_readable(f, ms)
}

/// `mknod`: creates a FIFO, character device, block device or socket at `p` (api-0.87, mv's
/// CONTRACT_REQUEST §1). `rdev` is the device it stands for (0 for a FIFO or a socket);
/// any other kind is `InvalidInput`. A FIFO needs no privilege; a device usually does
/// (`EPERM`).
pub fn mknod(p: &Path, kind: FileKind, mode: u32, rdev: u64) -> io::Result<()> {
    imp::mknod(p, kind, mode, rdev)
}

/// The extended attributes of `p`, every name the caller may read with its value, in the
/// order the file system lists them (api-0.90, cp's CONTRACT_REQUEST §2: `--preserve=xattr`).
/// `follow: false` reads a symbolic link's own. A file system without them answers
/// `ENOTSUP`; a name removed between the list and the read is left out.
pub fn xattrs(p: &Path, follow: bool) -> io::Result<Vec<(Vec<u8>, Vec<u8>)>> {
    imp::xattrs(p, follow)
}

/// Sets extended attribute `name` of `p` to `value`, creating or replacing it (api-0.90).
pub fn set_xattr(p: &Path, name: &[u8], value: &[u8], follow: bool) -> io::Result<()> {
    imp::set_xattr(p, name, value, follow)
}

/// Closes `f` and reports what `close(2)` answered (api-0.87, mktemp's CONTRACT_REQUEST
/// §1): an NFS or quota error can surface only there. Dropping a `File` ignores it.
pub fn close_file(f: File) -> io::Result<()> {
    imp::close_file(f)
}

/// `fchmod`: the mode of an open file, not of a name.
pub fn set_file_mode(f: &File, mode: u32) -> io::Result<()> {
    imp::set_file_mode(f, mode)
}

/// [`xattrs`] of an open file (api-0.150).
pub fn file_xattrs(f: &File) -> io::Result<Vec<(Vec<u8>, Vec<u8>)>> {
    imp::file_xattrs(f)
}

/// [`set_xattr`] on an open file (api-0.150).
pub fn set_file_xattr(f: &File, name: &[u8], value: &[u8]) -> io::Result<()> {
    imp::set_file_xattr(f, name, value)
}

/// `fchown`; `None` leaves an id unchanged.
pub fn set_file_owner(f: &File, uid: Option<u32>, gid: Option<u32>) -> io::Result<()> {
    imp::set_file_owner(f, uid, gid)
}

/// `futimens`: times in ns since the epoch; `None` leaves a time unchanged.
pub fn set_file_times(f: &File, atime: Option<i64>, mtime: Option<i64>) -> io::Result<()> {
    imp::set_file_times(f, atime.into(), mtime.into())
}

/// [`set_file_times`] with "now" as a choice for either time (api-0.91).
pub fn set_file_times_to(f: &File, atime: SetTime, mtime: SetTime) -> io::Result<()> {
    imp::set_file_times(f, atime, mtime)
}

pub fn statfs(p: &Path) -> io::Result<FsStats> {
    imp::statfs(p)
}

/// The major number of a packed device number ([`FileMeta::dev`]/[`FileMeta::rdev`]), as
/// the C library's `major()` splits it (glibc's encoding interleaves the halves, so this is
/// not a plain shift). `None` where the platform has no device numbers.
pub fn dev_major(dev: u64) -> Option<u64> {
    imp::dev_major(dev)
}

/// The minor number of a packed device number; see [`dev_major`].
pub fn dev_minor(dev: u64) -> Option<u64> {
    imp::dev_minor(dev)
}

/// Packs a major and a minor number into a device number, as the C library's `makedev()`
/// (api-0.123, mknod): the inverse of [`dev_major`]/[`dev_minor`]. `None` where the platform
/// has no device numbers or a number does not fit (each half is 32 bits on Linux).
pub fn makedev(major: u64, minor: u64) -> Option<u64> {
    imp::makedev(major, minor)
}

/// Flushes every file system's cached writes (`sync(2)`, api-0.123, sync). It schedules or
/// waits as the kernel does; it cannot fail.
pub fn sync_all_filesystems() {
    imp::sync_all_filesystems()
}

/// Opens `p` only to flush it (api-0.123, sync), as GNU's `sync FILE` does: read-only and
/// non-blocking (a FIFO does not wait for a writer), then blocking again; when reading is
/// refused (`EACCES`), write-only. The error is the read-only open's.
pub fn open_for_sync(p: &Path) -> io::Result<File> {
    imp::open_for_sync(p)
}

/// Flushes the file system that holds `f` (`syncfs(2)`, api-0.123, `sync -f`). Where the
/// platform has no `syncfs`, every file system (`sync(2)`).
pub fn sync_file_system(f: &File) -> io::Result<()> {
    imp::sync_file_system(f)
}

/// Which components of a name [`canonicalize`] requires to exist (`realpath -e/-m`,
/// `readlink -e/-f/-m`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CanonMode {
    /// Every component must exist (`-e`).
    Existing,
    /// All but the last component must exist (`readlink -f`, `realpath`'s default).
    AllButLast,
    /// No component needs to exist (`-m`).
    Missing,
}

/// How [`canonicalize`] treats symbolic links.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CanonLinks {
    /// Expand each link as it is met (`realpath -P`, `readlink -f`).
    #[default]
    Follow,
    /// Expand none: `.`/`..` are resolved by name (`realpath -s`).
    Keep,
    /// `..` by name first, then the links of the result (`realpath -L`).
    Logical,
}

/// GNU's `canonicalize_filename_mode` (gnulib `canonicalize.c`): the absolute form of
/// `name` (relative to `cwd`), with GNU's rules and errnos: a trailing `/`, `/.` or `/..`
/// needs a directory (`ENOTDIR`), a link cycle is `ELOOP` (walked past under
/// [`CanonMode::Missing`]), an empty name is `ENOENT`. No authorization: callers go
/// through `AuthFs::canonicalize`.
pub fn canonicalize(
    cwd: &Path,
    name: &Path,
    mode: CanonMode,
    links: CanonLinks,
) -> io::Result<PathBuf> {
    imp::canonicalize(cwd, name, mode, links)
}

/// One directory entry as `readdir` returns it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawDirEntry {
    pub name: std::ffi::OsString,
    /// `d_type`, when the file system fills it in.
    pub kind: Option<FileKind>,
    /// `d_ino`, where the platform has one.
    pub inode: Option<u64>,
}

/// The entries of a directory in the order the file system returns them, `.` and `..`
/// included (`opendir`/`readdir`). `ls -f`/`-U -a` print exactly this order. A read error
/// after the first entries is the iterator's last item.
pub fn read_dir_raw(p: &Path) -> io::Result<Box<dyn Iterator<Item = io::Result<RawDirEntry>>>> {
    imp::read_dir_raw(p)
}

/// How [`DirFd::open_write_at`] opens an entry (api-0.151). `mode` (before the umask) is for
/// a file it creates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpenAt {
    pub create: bool,
    pub exclusive: bool,
    pub truncate: bool,
    pub append: bool,
    pub mode: u32,
}

/// An open directory whose entries are reached by name relative to it, never through a
/// symbolic link (api-0.53): see [`open_dir`]. On Unix a descriptor (`openat`,
/// `fstatat`, `unlinkat`); elsewhere a path, without that guarantee.
pub use imp::DirFd;
pub use imp::{Pin, file_clock, link, pin, rename_into};
#[cfg(windows)]
pub use windows::{Rights, who_may};

/// Opens directory `p` for a descriptor-relative walk. `follow == false` refuses a symbolic
/// link as the last component.
pub fn open_dir(p: &Path, follow: bool) -> io::Result<DirFd> {
    imp::open_dir(p, follow)
}

/// [`open_dir`] for a directory only entered, never listed: no read permission needed
/// (api-0.151).
pub fn enter_dir(p: &Path, follow: bool) -> io::Result<DirFd> {
    imp::enter_dir(p, follow)
}

/// The process's soft limit on open descriptors (`RLIMIT_NOFILE`, api-0.66); `None` when it
/// is unlimited, unknown, or the platform's directory handles hold none.
pub fn open_files_limit() -> Option<u64> {
    imp::open_files_limit()
}

/// The CPU counts `nproc` reports (api-0.107): `(available, configured)`. `available` is
/// the processors this process may run on (its affinity mask, `sched_getaffinity`; gnulib's
/// `NPROC_CURRENT`), `configured` the processors the system has
/// (`sysconf(_SC_NPROCESSORS_CONF)`, `NPROC_ALL`). Neither reads cgroup quotas, as GNU
/// does not (`std::thread::available_parallelism` does). Where there is no such call, both
/// are `available_parallelism`.
pub fn cpu_counts() -> (usize, usize) {
    imp::cpu_counts()
}

/// The computer's memory in bytes (api-0.170): what `xz --memlimit=50%` is a part of. Not a
/// container's limit. `None` where there is no way to ask.
pub fn physical_memory() -> Option<u64> {
    imp::physical_memory()
}

/// Caps the size of every file this process writes (`RLIMIT_FSIZE`, soft limit only) and
/// ignores `SIGXFSZ`, so a write past `bytes` fails with `EFBIG` ("File too large") instead
/// of killing the process. A test hook (api-0.96): the fuzz sandbox's bound on files a
/// fuzzed argument names (shuf's CONTRACT_REQUEST §2). A no-op where there are no rlimits.
pub fn limit_file_size(bytes: u64) -> io::Result<()> {
    imp::limit_file_size(bytes)
}

/// The error of a write refused by a disk quota (`EDQUOT`, "Disk quota exceeded"; api-0.97):
/// what [`AuthFs::open_write`](../gvnix_applet_api/struct.AuthFs.html) answers once the
/// `GVNIX_TEST_MAX_FILES` test budget is spent. Where the platform has no `EDQUOT`, an
/// `Other` error with the same words.
pub fn quota_exceeded() -> io::Error {
    imp::quota_exceeded()
}

/// `Some((st_size, st_blksize))` when `f` is a regular file, the case where coreutils'
/// `usable_st_size` trusts the size; `None` for anything else. `st_blksize` is GNU's
/// `ST_BLKSIZE`: 512 when the platform reports none or an absurd value.
pub fn sized_file(f: &File) -> Option<(u64, u64)> {
    imp::sized_file(f)
}

/// The VM page size (`sysconf(_SC_PAGESIZE)`); 4096 where the platform has no answer.
pub fn page_size() -> u64 {
    imp::page_size()
}

/// Fills `buf` from the operating system's cryptographically secure generator
/// (`getrandom(2)` on Linux). For names an attacker must not guess; never seeded.
pub fn secure_random(buf: &mut [u8]) -> io::Result<()> {
    imp::secure_random(buf)
}

/// Creates a directory with `mode` (subject to the umask) where the platform has modes.
pub fn create_dir_mode(p: &Path, mode: Option<u32>) -> io::Result<()> {
    imp::create_dir_mode(p, mode)
}

/// Opens a file for writing, creating it with `mode` where the platform has modes.
pub fn open_write(p: &Path, o: &std::fs::OpenOptions, mode: Option<u32>) -> io::Result<File> {
    imp::open_write(p, o, mode)
}

/// A `Stdio` for a child process that writes to this process's stdout/stderr, without
/// closing ours when the child's handle is dropped.
pub fn inherit_stream(s: Stream) -> io::Result<std::process::Stdio> {
    imp::inherit_stream(s)
}

/// One of this process's standard streams as an unbuffered `File` (a duplicate of the
/// descriptor), so the runner can buffer it itself (`io::stdout()` is line-buffered).
/// `None` where the platform can't do that; use `std::io::stdout()` etc. instead.
pub fn stream_file(s: Stream) -> Option<File> {
    imp::stream_file(s)
}

/// Creates `p` with `contents`, readable and writable by the owner only (0600 on Unix), and
/// fails if it exists (`gvnix ports new`: a template may hold secrets later).
pub fn create_private(p: &Path, contents: &[u8]) -> io::Result<()> {
    imp::create_private(p, contents)
}

/// A file that exists in memory only, holding `contents`, for a program that wants a secret in
/// a file ([`pass_to_child`]). Linux; `Unsupported` elsewhere.
pub fn memory_file(contents: &[u8]) -> io::Result<File> {
    imp::memory_file(contents)
}

/// Lets the program that `cmd` starts, and no other, inherit `f`. The name it opens it by.
pub fn pass_to_child(cmd: &mut std::process::Command, f: &File) -> io::Result<String> {
    imp::pass_to_child(cmd, f)
}

/// Asks on the terminal itself, whatever the standard streams are, for a line that is not
/// shown while it is typed. `None`: this process has no terminal.
pub fn ask_unseen(prompt: &str) -> io::Result<Option<String>> {
    imp::ask_unseen(prompt)
}

/// Makes the folders of `p` that do not exist, each for this user only (0700; on Windows an
/// access list with this user and the system). Those that exist stay as they are.
pub fn create_private_dirs(p: &Path) -> io::Result<()> {
    if p.as_os_str().is_empty() || p.is_dir() {
        return Ok(());
    }
    if let Some(up) = p.parent() {
        create_private_dirs(up)?;
    }
    match imp::create_private_dir(p) {
        // made by another process meanwhile
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists && p.is_dir() => Ok(()),
        r => r,
    }
}

/// Takes everybody else's rights to the file at `p` (0600, or that access list).
pub fn make_private(p: &Path) -> io::Result<()> {
    imp::make_private(p)
}

/// The user's home folder by `$HOME`; on Windows `%USERPROFILE%` when that is not set.
pub fn user_home(env: &dyn Fn(&str) -> Option<std::ffi::OsString>) -> Option<std::ffi::OsString> {
    let set = |k| env(k).filter(|h| !h.is_empty());
    set("HOME").or_else(|| cfg!(windows).then(|| set("USERPROFILE")).flatten())
}

/// gvnix's own folder: `$GVNIX_HOME`, else `~/.gvnix`, on Windows `%LOCALAPPDATA%\gvnix`.
pub fn gvnix_home(env: &dyn Fn(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> {
    let set = |k| env(k).filter(|h| !h.is_empty());
    if let Some(h) = set("GVNIX_HOME") {
        return Some(h.into());
    }
    if cfg!(windows) {
        // unset in some sessions of another user (`runas`), where the folder is the same
        let local = set("LOCALAPPDATA").map(PathBuf::from);
        let local =
            local.or_else(|| Some(PathBuf::from(set("USERPROFILE")?).join("AppData\\Local")));
        if let Some(d) = local {
            return Some(d.join("gvnix"));
        }
    }
    user_home(env).map(|h| PathBuf::from(h).join(".gvnix"))
}

/// Where the computer's administrator configures gvnix. None on Windows: `\etc\gvnix` there is
/// a folder that any user may make.
pub fn system_config_dir() -> Option<&'static Path> {
    (!cfg!(windows)).then(|| Path::new("/etc/gvnix"))
}

/// Where gvnix keeps what belongs to the whole computer; none on Windows, for the same reason.
pub fn system_data_dir() -> Option<&'static Path> {
    (!cfg!(windows)).then(|| Path::new("/var/lib/gvnix"))
}

/// The local time zone as a POSIX `TZ` value where the system has no zone file (Windows).
pub fn zone_rule() -> Option<String> {
    imp::zone_rule()
}

/// How many people are signed in, where a system call says so (Windows).
pub fn signed_in_users() -> Option<u64> {
    imp::signed_in_users()
}

/// The effective user id (the owner a 0600 secrets file must have); `None` where there is
/// no such notion.
pub fn euid() -> Option<u32> {
    imp::euid()
}

/// Whether this process may change what belongs to the whole computer: root, or an elevated
/// administrator on Windows.
pub fn elevated() -> bool {
    #[cfg(windows)]
    return desktop_win::elevated();
    #[cfg(not(windows))]
    return euid() == Some(0);
}

/// Hold this around starting a child (fork + exec) in a process that called
/// [`forward_signals_to_children`]: the signal that ends the process waits for the launch,
/// so the child is among those it signals, and no launch starts after it.
#[must_use]
pub fn launch_guard() -> impl Drop {
    imp::launch_guard()
}

/// For a non-interactive shell (`gvnix sh -c`, a script; M7 B8): SIGINT, SIGTERM and SIGHUP
/// sent to this process with `kill(2)` are forwarded to its direct children (a pipeline's
/// worker, external commands), which a signal from a terminal reached already; then this
/// process ends by the signal, as a non-interactive bash does. Linux and Android find the
/// children by their parent pid; elsewhere the signal only ends this process.
pub fn forward_signals_to_children() -> io::Result<()> {
    imp::forward_signals_to_children()
}

/// Names the calling thread (what `ps -L`, `top -H` and `/proc/*/task/*/comm` show; for a
/// process's first thread, also what `ps -e` shows). Linux keeps 15 bytes: the name is cut
/// there, on a character boundary. A no-op where threads have no such name.
pub fn set_thread_name(name: &str) {
    let mut end = name.len().min(15);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    imp::set_thread_name(&name[..end]);
}

/// Removes every environment variable whose name starts with `prefix` and returns them
/// (secrets: `GVNIX_CRED_*`, 02 §10). Call at the start of `main`, before any thread starts:
/// changing the environment is not thread-safe.
pub fn take_env_prefix(prefix: &str) -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    let taken: Vec<_> = std::env::vars_os()
        .filter(|(k, _)| k.to_str().is_some_and(|k| k.starts_with(prefix)))
        .collect();
    for (k, _) in &taken {
        // SAFETY: documented precondition: called before any other thread exists, so no
        // thread reads the environment while it changes.
        unsafe { std::env::remove_var(k) };
    }
    taken
}

/// An inherited descriptor (`--port X=fd:3` with the shell's `3>f`) as a `File` that owns a
/// duplicate. Fails with `EBADF` when `n` is not open in this process.
pub fn inherited_fd(n: i32) -> io::Result<File> {
    imp::inherited_fd(n)
}

/// Metadata of a standard stream (what it is connected to).
pub fn stream_metadata(s: Stream) -> Option<FileMeta> {
    let f = stream_file(s)?;
    sys().file_metadata(&f).ok()
}

/// Whether an open file was opened for appending (`>>`, `O_APPEND`).
pub fn is_append(f: &File) -> bool {
    imp::is_append(f)
}

/// The shell-style exit code of a child: its code, or `128 + signal`.
pub fn exit_code(st: &std::process::ExitStatus) -> u8 {
    if let Some(c) = st.code() {
        return u8::try_from(c & 0xff).unwrap_or(1);
    }
    imp::signal_of(st).map_or(1, |s| 128u8.saturating_add(s))
}

/// Sends SIGINT (or the platform's nearest equivalent: terminate) to a child.
pub fn interrupt(child: &mut std::process::Child) -> io::Result<()> {
    imp::interrupt(child)
}

/// An absolute path for `p` relative to `cwd` (no file-system access).
pub fn absolutize(cwd: &Path, p: &Path) -> PathBuf {
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        cwd.join(p)
    }
}

/// The files an `exec` of `prog` starts, for the policy (api-0.133, owner 2026-12-08): the
/// absolute path of the program and, when a symbolic link is on the way, the path with every
/// link resolved. A name with a `/` is taken relative to `cwd`; a bare name is looked up as
/// `execvp` does, in `path` (`/bin:/usr/bin` when unset; an empty entry is `cwd`), the first
/// regular file with an execute bit. Empty when nothing is found: the start fails anyway.
pub fn program_paths(
    prog: &std::ffi::OsStr,
    path: Option<&std::ffi::OsStr>,
    cwd: &Path,
) -> Vec<PathBuf> {
    let p = Path::new(prog);
    let found = if prog.as_encoded_bytes().contains(&b'/') {
        Some(absolutize(cwd, p))
    } else {
        let path = path.unwrap_or(std::ffi::OsStr::new("/bin:/usr/bin"));
        std::env::split_paths(path)
            .map(|d| absolutize(cwd, &d).join(p))
            .find(|c| is_executable_file(c))
    };
    resolved_paths(found)
}

/// [`program_paths`] for a program already found (`gvnix sh`'s launch: brush searched
/// `PATH`): `prog` made absolute against `cwd`, and its links resolved.
pub fn found_program_paths(prog: &Path, cwd: &Path) -> Vec<PathBuf> {
    resolved_paths(Some(absolutize(cwd, prog)))
}

fn resolved_paths(found: Option<PathBuf>) -> Vec<PathBuf> {
    let Some(abs) = found else {
        return Vec::new();
    };
    let real = std::fs::canonicalize(&abs).ok().filter(|r| *r != abs);
    std::iter::once(abs).chain(real).collect()
}

fn is_executable_file(p: &Path) -> bool {
    match std::fs::metadata(p) {
        #[cfg(unix)]
        Ok(m) => {
            use std::os::unix::fs::PermissionsExt as _;
            m.is_file() && m.permissions().mode() & 0o111 != 0
        }
        #[cfg(not(unix))]
        Ok(m) => m.is_file(),
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Elsewhere `\` is a character of a name.
    #[test]
    fn a_path_goes_on_with_its_own_separator() {
        let win = cfg!(windows);
        let back = if win { "\\" } else { "/" };
        for (dir, want) in [
            ("a", "/"),
            ("a/", ""),
            ("a/b", "/"),
            ("C:/a", "/"),
            (r"C:\a", back),
            (r"C:/a\b", back),
            (r"C:\a/b", "/"),
            (r"a\", if win { "" } else { "/" }),
        ] {
            assert_eq!(joint(dir.as_bytes()), want, "{dir}");
        }
        let want: &[u8] = if win { b"C:/a/b" } else { br"C:\a/b" };
        assert_eq!(&*slashes(br"C:\a/b"), want);
    }

    /// On a glibc build the table is the C library's own text, number for number (so the
    /// x86-64 binary prints what it printed before); on musl it is the table, not musl's.
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    #[test]
    fn glibc_strerror_is_the_c_librarys() {
        for n in 0..=140 {
            // SAFETY: strerror returns a valid C string; read before the next call
            let c = unsafe { std::ffi::CStr::from_ptr(libc::strerror(n)) };
            assert_eq!(glibc_strerror(n), c.to_string_lossy(), "errno {n}");
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn error_text_uses_glibcs_words() {
        let t = |n| error_text(&io::Error::from_raw_os_error(n));
        assert_eq!(t(libc::ELOOP), "Too many levels of symbolic links");
        assert_eq!(t(libc::ERANGE), "Numerical result out of range");
        assert_eq!(t(libc::EOVERFLOW), "Value too large for defined data type");
        assert_eq!(t(libc::ENAMETOOLONG), "File name too long");
        assert_eq!(t(libc::EBUSY), "Device or resource busy");
        assert_eq!(t(41), "Unknown error 41");
        let other = io::Error::other("no errno");
        assert_eq!(error_text(&other), "no errno");
        let musl = io::Error::other("failed to lookup address information: Name does not resolve");
        assert_eq!(
            error_text(&musl),
            "failed to lookup address information: Name or service not known"
        );
        let glibc =
            io::Error::other("failed to lookup address information: Name or service not known");
        assert_eq!(error_text(&glibc), glibc.to_string());
    }

    #[cfg(unix)]
    #[test]
    fn program_paths_follow_path_and_links() {
        let d = std::env::temp_dir().join(format!("gvnix-progpaths-{}", std::process::id()));
        let bin = d.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let real = bin.join("prog");
        std::fs::write(&real, "#!/bin/sh\n").unwrap();
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::os::unix::fs::symlink("prog", bin.join("alias")).unwrap();
        std::fs::write(bin.join("plain"), "x").unwrap(); // no execute bit: skipped
        let real = std::fs::canonicalize(&real).unwrap();
        let bin = real.parent().unwrap().to_path_buf();
        let path = std::ffi::OsString::from(format!("/nonexistent:{}", bin.display()));
        let os = std::ffi::OsStr::new;
        assert_eq!(
            program_paths(os("prog"), Some(&path), &d),
            vec![real.clone()]
        );
        assert_eq!(
            program_paths(os("alias"), Some(&path), &d),
            vec![bin.join("alias"), real.clone()]
        );
        assert!(program_paths(os("plain"), Some(&path), &d).is_empty());
        assert!(program_paths(os("missing"), Some(&path), &d).is_empty());
        // a name with a slash is not searched, and is relative to cwd
        assert_eq!(
            program_paths(os("./prog"), Some(os("/nonexistent")), &bin).last(),
            Some(&real)
        );
        assert_eq!(
            found_program_paths(Path::new("alias"), &bin),
            vec![bin.join("alias"), real]
        );
        let _ = std::fs::remove_file(bin.join("alias"));
        let _ = std::fs::remove_file(bin.join("prog"));
        let _ = std::fs::remove_file(bin.join("plain"));
        let _ = std::fs::remove_dir(&bin);
        let _ = std::fs::remove_dir(&d);
    }

    #[cfg(unix)]
    #[test]
    fn blksize_and_statfs_carry_what_stat_prints() {
        use std::os::unix::fs::MetadataExt;
        let m = sys().metadata(Path::new("/"), true).unwrap();
        assert_eq!(m.blksize, Some(std::fs::metadata("/").unwrap().blksize()));
        let f = statfs(Path::new("/")).unwrap();
        assert!(f.io_size > 0 && f.block_size > 0);
        assert!(f.name_max.is_some_and(|n| n > 0));
        assert!(f.fsid.is_some());
        #[cfg(any(target_os = "linux", target_os = "android"))]
        {
            assert!(f.fs_type.is_some_and(|t| t != 0));
            // /proc is always procfs, magic 0x9fa0, with GNU's fsid layout of a 32-bit id
            if let Ok(p) = statfs(Path::new("/proc")) {
                assert_eq!(p.fs_type, Some(0x9FA0));
                assert_eq!(p.fs_type.and_then(fs_type_name), Some("proc"));
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn device_numbers_split_as_libc_does() {
        // glibc interleaves the halves: a plain `>> 8` / `& 0xff` is wrong past minor 255
        // and major 4095.
        #[allow(clippy::unnecessary_cast, clippy::useless_conversion)]
        for (ma, mi) in [(8u32, 1u32), (259, 5), (4096, 300), (0x12345, 0xabcde)] {
            let d = libc::makedev(ma as _, mi as _) as u64;
            #[cfg(any(target_os = "linux", target_os = "android"))]
            {
                assert_eq!(dev_major(d), Some(u64::from(ma)));
                assert_eq!(dev_minor(d), Some(u64::from(mi)));
            }
            #[cfg(not(any(target_os = "linux", target_os = "android")))]
            let _ = (dev_major(d), dev_minor(d));
        }
    }

    #[test]
    fn errno_names_and_texts() {
        let e = io::Error::from(io::ErrorKind::NotFound);
        assert_eq!(errno_name(&e), Some("ENOENT"));
        let e = std::fs::File::open("/definitely/not/here").unwrap_err();
        assert_eq!(errno_name(&e), Some("ENOENT"));
        #[cfg(unix)]
        assert_eq!(
            errno_name(&io::Error::from_raw_os_error(libc::ERANGE)),
            Some("ERANGE")
        );
        assert_eq!(error_text(&e), "No such file or directory");
    }

    #[cfg(unix)]
    #[test]
    fn uname_reports_this_system() {
        let u = sys().uname().unwrap();
        let os = if cfg!(target_os = "macos") {
            &b"Darwin"[..]
        } else {
            b"Linux"
        };
        assert_eq!(u.sysname, os);
        for f in [&u.nodename, &u.release, &u.version, &u.machine] {
            assert!(!f.is_empty() && !f.contains(&0), "{u:?}");
        }
    }

    #[test]
    fn metadata_of_a_file_and_dir() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("a");
        std::fs::write(&f, b"xyz").unwrap();
        let m = sys().metadata(&f, true).unwrap();
        assert_eq!((m.kind, m.size), (FileKind::File, 3));
        assert!(m.mtime.is_some());
        assert_eq!(sys().metadata(d.path(), true).unwrap().kind, FileKind::Dir);
        let fm = sys().file_metadata(&File::open(&f).unwrap()).unwrap();
        assert_eq!(fm.identity(), m.identity());
    }

    #[cfg(unix)] // on Windows a link needs a right the user may not have
    #[test]
    fn symlink_and_lstat() {
        let d = tempfile::tempdir().unwrap();
        let l = d.path().join("l");
        symlink(Path::new("target"), &l, LinkKind::File).unwrap();
        assert_eq!(sys().metadata(&l, false).unwrap().kind, FileKind::Symlink);
        assert!(sys().metadata(&l, true).is_err());
    }

    #[cfg(unix)] // Windows: windows.rs
    #[test]
    fn modes_and_times() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("a");
        std::fs::write(&f, b"").unwrap();
        set_mode(&f, 0o600, true).unwrap();
        assert_eq!(
            sys().metadata(&f, true).unwrap().mode.unwrap() & 0o777,
            0o600
        );
        set_times(&f, None, Some(1_000_000_000), true).unwrap();
        assert_eq!(sys().metadata(&f, true).unwrap().mtime, Some(1_000_000_000));
    }

    #[cfg(unix)]
    #[test]
    fn users_and_clock() {
        assert_eq!(sys().user_name(0).as_deref(), Some("root"));
        assert!(sys().now_ns() > 1_700_000_000_000_000_000);
        assert!(statfs(Path::new("/")).unwrap().blocks > 0);
    }
}
