//! What a program with a page needs on Windows: is it an administrator, is the browser still
//! connected, opening the page, the computer's name, a password that does not show.

use crate::windows::{ask, last, token, wide};
use std::io;
use std::os::windows::io::RawSocket;
use windows_sys::Win32::Foundation::{HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation};
use windows_sys::Win32::Networking::WinSock::{
    POLLERR, POLLHUP, POLLNVAL, POLLRDNORM, WSAPOLLFD, WSAPoll,
};
use windows_sys::Win32::Security::{TOKEN_ELEVATION, TokenElevation};
use windows_sys::Win32::System::Console::{
    ENABLE_ECHO_INPUT, GetConsoleMode, GetStdHandle, STD_INPUT_HANDLE, SetConsoleMode,
};
use windows_sys::Win32::System::SystemInformation::{ComputerNameDnsHostname, GetComputerNameExW};
use windows_sys::Win32::System::Threading::GetCurrentProcess;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// "Run as administrator", or an account without that question. `true` when it cannot be told.
pub(crate) fn elevated() -> bool {
    // SAFETY: the pseudo-handle of this process.
    let t = token(unsafe { GetCurrentProcess() });
    match t.and_then(|t| ask(&t, TokenElevation)) {
        // SAFETY: the call wrote this structure to `e`.
        Ok(e) => unsafe { (*e.as_ptr().cast::<TOKEN_ELEVATION>()).TokenIsElevated != 0 },
        Err(_) => true,
    }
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
