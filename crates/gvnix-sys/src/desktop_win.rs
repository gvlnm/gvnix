//! What a program with a page needs on Windows: is it an administrator, is the browser still
//! connected, opening the page, the computer's name, a password that does not show.

use crate::windows::{Owned, last, token, wide};
use std::io;
use std::os::windows::io::{AsRawHandle as _, RawSocket};
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::{HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation};
use windows_sys::Win32::Networking::WinSock::{
    POLLERR, POLLHUP, POLLNVAL, POLLRDNORM, WSAPOLLFD, WSAPoll,
};
use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TokenElevation};
use windows_sys::Win32::System::Console::{
    ENABLE_ECHO_INPUT, GetConsoleMode, GetStdHandle, STD_INPUT_HANDLE, SetConsoleMode,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_CPU_RATE_CONTROL_ENABLE,
    JOB_OBJECT_CPU_RATE_CONTROL_HARD_CAP, JOB_OBJECT_LIMIT, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOB_OBJECT_LIMIT_PROCESS_MEMORY, JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK,
    JOBOBJECT_CPU_RATE_CONTROL_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectCpuRateControlInformation, JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows_sys::Win32::System::SystemInformation::{ComputerNameDnsHostname, GetComputerNameExW};
use windows_sys::Win32::System::Threading::{
    BELOW_NORMAL_PRIORITY_CLASS, GetCurrentProcess, SetPriorityClass,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// "Run as administrator", or an account without that question. `true` when it cannot be told.
pub(crate) fn elevated() -> bool {
    // SAFETY: the pseudo-handle of this process.
    let Ok(t) = token(unsafe { GetCurrentProcess() }) else {
        return true;
    };
    let mut e = TOKEN_ELEVATION { TokenIsElevated: 1 };
    let (size, mut n) = (size_of::<TOKEN_ELEVATION>() as u32, 0);
    // SAFETY: the token is open and `e` has the size given. Windows takes no larger size for this
    // question (ERROR_BAD_LENGTH), unlike for the others.
    let ok =
        unsafe { GetTokenInformation(t.get(), TokenElevation, (&raw mut e).cast(), size, &mut n) };
    ok == 0 || e.TokenIsElevated != 0
}

/// Whether the other end of the connection has closed it. The socket must be open; one that is
/// not counts as closed.
pub fn peer_hung_up(s: RawSocket) -> bool {
    let mut p = WSAPOLLFD {
        fd: s as usize,
        events: POLLRDNORM,
        revents: 0,
    };
    // SAFETY: one valid entry, no wait; a bad socket number is an answer, not a fault.
    let n = unsafe { WSAPoll(&mut p, 1, 0) };
    n > 0 && p.revents & (POLLHUP | POLLERR | POLLNVAL) != 0
}

/// Programs started from here on do not get this socket. Those that Rust accepts are given to
/// every child otherwise, and the connection then lives as long as the child does.
pub fn keep_from_children(s: RawSocket) -> io::Result<()> {
    // SAFETY: changes one flag of a handle; a wrong one is an error, not a fault.
    if unsafe { SetHandleInformation(s as usize as HANDLE, HANDLE_FLAG_INHERIT, 0) } == 0 {
        return Err(last());
    }
    Ok(())
}

/// What one command of the page may use: more than any of ours needs, less than would make a
/// small computer stop.
const COMMAND_MEMORY: usize = 2 << 30;

/// Ends the child when this process ends, also when it is killed or crashes, and limits the
/// child's memory. A browser that this process opens is not a child of this kind.
pub fn end_with_us(child: &std::process::Child) -> io::Result<()> {
    join(commands()?, child)
}

/// The job of all commands of the page.
fn commands() -> io::Result<&'static Owned> {
    static JOB: OnceLock<Option<Owned>> = OnceLock::new();
    JOB.get_or_init(|| job(JOB_OBJECT_LIMIT_PROCESS_MEMORY, COMMAND_MEMORY).ok())
        .as_ref()
        .ok_or_else(|| io::ErrorKind::Unsupported.into())
}

/// The commands together get at most this part of all processors; 100: no limit.
pub(crate) fn limit_commands(percent: u32) -> io::Result<()> {
    let j = commands()?;
    // SAFETY: a structure of numbers, all of which may be 0.
    let mut r: JOBOBJECT_CPU_RATE_CONTROL_INFORMATION = unsafe { std::mem::zeroed() };
    if percent < 100 {
        r.ControlFlags = JOB_OBJECT_CPU_RATE_CONTROL_ENABLE | JOB_OBJECT_CPU_RATE_CONTROL_HARD_CAP;
        // in hundredths of a percent
        r.Anonymous.CpuRate = percent * 100;
    }
    // SAFETY: the job is open, and `r` has the size given.
    let ok = unsafe {
        SetInformationJobObject(
            j.get(),
            JobObjectCpuRateControlInformation,
            (&raw const r).cast(),
            size_of_val(&r) as u32,
        )
    };
    if ok == 0 { Err(last()) } else { Ok(()) }
}

/// The user's other programs come first.
pub(crate) fn make_way(child: &std::process::Child) -> io::Result<()> {
    // SAFETY: the handle is open.
    if unsafe { SetPriorityClass(child.as_raw_handle(), BELOW_NORMAL_PRIORITY_CLASS) } == 0 {
        return Err(last());
    }
    Ok(())
}

/// Programs in it end when its last handle is closed, by us or by the system.
fn job(flags: JOB_OBJECT_LIMIT, memory: usize) -> io::Result<Owned> {
    // SAFETY: no name and no access list; the handle is private to this process.
    let j = Owned::new(unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) });
    let j = j.ok_or_else(last)?;
    // SAFETY: a structure of numbers, all of which may be 0.
    let mut l: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
    l.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | flags;
    l.ProcessMemoryLimit = memory;
    // SAFETY: the job is open, and `l` has the size given.
    let ok = unsafe {
        SetInformationJobObject(
            j.get(),
            JobObjectExtendedLimitInformation,
            (&raw const l).cast(),
            size_of_val(&l) as u32,
        )
    };
    if ok == 0 { Err(last()) } else { Ok(j) }
}

fn join(j: &Owned, child: &std::process::Child) -> io::Result<()> {
    // SAFETY: both handles are open.
    if unsafe { AssignProcessToJobObject(j.get(), child.as_raw_handle()) } == 0 {
        return Err(last());
    }
    Ok(())
}

/// A program with everything it does: it ends when this is dropped or this process ends. The
/// programs that it starts itself, as a browser, go on.
pub struct Leash(#[expect(dead_code, reason = "closed when dropped")] Owned);

impl Leash {
    pub fn on(child: &std::process::Child) -> io::Result<Self> {
        let j = job(JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK, 0)?;
        join(&j, child)?;
        Ok(Leash(j))
    }
}

/// Opens a file or an address with the program the user has chosen for it.
pub fn open_for_user(what: &str) -> io::Result<()> {
    let (open, w) = (wide("open"), wide(what));
    // SAFETY: both strings end with a NUL; the rest may be null.
    let r = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            open.as_ptr(),
            w.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    // more than 32: started
    if r as usize > 32 { Ok(()) } else { Err(last()) }
}

pub fn host_name() -> Option<String> {
    let mut b = [0u16; 256];
    let mut n = b.len() as u32;
    // SAFETY: `b` has the size given; the call writes the length to `n`.
    let ok = unsafe { GetComputerNameExW(ComputerNameDnsHostname, b.as_mut_ptr(), &mut n) };
    (ok != 0).then(|| String::from_utf16_lossy(&b[..n as usize]))
}

/// The console shows nothing of what is typed while this lives.
pub struct NoEcho(HANDLE, u32);

impl NoEcho {
    pub fn start() -> io::Result<Self> {
        let mut mode = 0;
        // SAFETY: the process's own input handle, and a place for its mode.
        unsafe {
            let h = GetStdHandle(STD_INPUT_HANDLE);
            if GetConsoleMode(h, &mut mode) == 0
                || SetConsoleMode(h, mode & !ENABLE_ECHO_INPUT) == 0
            {
                return Err(last());
            }
            Ok(NoEcho(h, mode))
        }
    }
}

impl Drop for NoEcho {
    fn drop(&mut self) {
        // SAFETY: as in `start`.
        unsafe { SetConsoleMode(self.0, self.1) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{TcpListener, TcpStream};
    use std::os::windows::io::AsRawSocket as _;

    #[test]
    fn a_closed_page_is_seen_at_once() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let page = TcpStream::connect(l.local_addr().unwrap()).unwrap();
        let (here, _) = l.accept().unwrap();
        assert!(!peer_hung_up(here.as_raw_socket()));
        drop(page);
        let t = std::time::Instant::now();
        while !peer_hung_up(here.as_raw_socket()) {
            assert!(t.elapsed().as_secs() < 5, "not seen");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[test]
    fn the_computer_has_a_name() {
        assert!(!host_name().unwrap().is_empty());
    }
}
