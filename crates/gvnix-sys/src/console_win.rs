//! The Windows console for a line editor: keys as the bytes that a Unix terminal sends.

use crate::windows::last;
use std::io;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows_sys::Win32::System::Console::{
    CONSOLE_SCREEN_BUFFER_INFO, CTRL_C_EVENT, DISABLE_NEWLINE_AUTO_RETURN, ENABLE_ECHO_INPUT,
    ENABLE_LINE_INPUT, ENABLE_PROCESSED_INPUT, ENABLE_PROCESSED_OUTPUT,
    ENABLE_VIRTUAL_TERMINAL_INPUT, ENABLE_VIRTUAL_TERMINAL_PROCESSING, GetConsoleMode,
    GetConsoleScreenBufferInfo, GetStdHandle, INPUT_RECORD, KEY_EVENT, PeekConsoleInputW,
    ReadConsoleInputW, ReadConsoleW, STD_ERROR_HANDLE, STD_INPUT_HANDLE, SetConsoleCtrlHandler,
    SetConsoleMode,
};
use windows_sys::Win32::System::Threading::WaitForSingleObject;

/// The process's console. It draws on stderr, as the line editor does.
#[derive(Default)]
pub struct RawConsole {
    /// The modes before [`RawConsole::start`], of the input and of the screen.
    before: Option<(u32, Option<u32>)>,
    /// Read, and not asked for yet.
    ready: Vec<u8>,
    /// The first half of a character of two units, whose second half is still to come.
    half: Option<u16>,
}

fn std_handle(which: u32) -> HANDLE {
    // SAFETY: a plain call; a missing handle makes the calls on it fail.
    unsafe { GetStdHandle(which) }
}

fn mode(h: HANDLE) -> Option<u32> {
    let mut m = 0;
    // SAFETY: the process's own handle, and a place for its mode.
    (unsafe { GetConsoleMode(h, &mut m) } != 0).then_some(m)
}

fn set_mode(h: HANDLE, m: u32) -> io::Result<()> {
    // SAFETY: the process's own handle.
    match unsafe { SetConsoleMode(h, m) } {
        0 => Err(last()),
        _ => Ok(()),
    }
}

/// Whether the event gives the reader something: a key going down that has a character. Keys going
/// up, Shift, the mouse and a new window size give nothing.
fn is_text(r: &INPUT_RECORD) -> bool {
    if u32::from(r.EventType) != KEY_EVENT {
        return false;
    }
    // SAFETY: the type says which part of the union is set.
    unsafe {
        let k = &r.Event.KeyEvent;
        k.bKeyDown != 0 && k.uChar.UnicodeChar != 0
    }
}

/// UTF-16 as it comes, in UTF-8; `half` keeps the first unit of a pair for the next call.
fn utf8(units: &[u16], half: &mut Option<u16>) -> Vec<u8> {
    let mut all: Vec<u16> = half
        .take()
        .into_iter()
        .chain(units.iter().copied())
        .collect();
    if all.last().is_some_and(|u| (0xD800..0xDC00).contains(u)) {
        *half = all.pop();
    }
    String::from_utf16_lossy(&all).into_bytes()
}

impl RawConsole {
    /// Keys come one at a time, unechoed, special ones as escape sequences and Ctrl-C as a byte.
    /// Windows 10 (1809) and later.
    pub fn start(&mut self) -> io::Result<()> {
        self.stop()?;
        let (keys, screen) = (std_handle(STD_INPUT_HANDLE), std_handle(STD_ERROR_HANDLE));
        let was = mode(keys).ok_or_else(last)?;
        let raw = was & !(ENABLE_LINE_INPUT | ENABLE_ECHO_INPUT | ENABLE_PROCESSED_INPUT);
        set_mode(keys, raw | ENABLE_VIRTUAL_TERMINAL_INPUT)?;
        let shown = mode(screen);
        self.before = Some((was, shown));
        if let Some(m) = shown {
            let vt = ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING;
            // `\n` starts a new line, as the editor expects
            set_mode(screen, (m | vt) & !DISABLE_NEWLINE_AUTO_RETURN)?;
        }
        Ok(())
    }

    /// The modes as they were before [`RawConsole::start`], for the commands.
    pub fn stop(&mut self) -> io::Result<()> {
        let Some((keys, screen)) = self.before.take() else {
            return Ok(());
        };
        if let Some(m) = screen {
            set_mode(std_handle(STD_ERROR_HANDLE), m)?;
        }
        set_mode(std_handle(STD_INPUT_HANDLE), keys)
    }

    /// What was typed, in UTF-8. Waits for a key.
    pub fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while self.ready.is_empty() && !buf.is_empty() {
            let (mut units, mut n) = ([0u16; 256], 0);
            // SAFETY: the process's own handle, and room for the units asked for.
            let ok = unsafe {
                ReadConsoleW(
                    std_handle(STD_INPUT_HANDLE),
                    units.as_mut_ptr().cast(),
                    units.len() as u32,
                    &mut n,
                    std::ptr::null(),
                )
            };
            if ok == 0 {
                return Err(last());
            }
            if n == 0 {
                return Ok(0);
            }
            self.ready = utf8(&units[..n as usize], &mut self.half);
        }
        let n = self.ready.len().min(buf.len());
        buf[..n].copy_from_slice(&self.ready[..n]);
        self.ready.drain(..n);
        Ok(n)
    }

    /// Whether more comes within `time`.
    pub fn wait(&mut self, time: Duration) -> io::Result<bool> {
        if !self.ready.is_empty() {
            return Ok(true);
        }
        let (keys, end) = (std_handle(STD_INPUT_HANDLE), Instant::now() + time);
        loop {
            let left = end.saturating_duration_since(Instant::now()).as_millis() as u32;
            // SAFETY: the process's own handle; one event of plain data, peeked and then taken.
            unsafe {
                if WaitForSingleObject(keys, left) != WAIT_OBJECT_0 {
                    return Ok(false);
                }
                let (mut r, mut n): (INPUT_RECORD, u32) = (std::mem::zeroed(), 0);
                if PeekConsoleInputW(keys, &mut r, 1, &mut n) == 0 {
                    return Err(last());
                }
                if n > 0 && is_text(&r) {
                    return Ok(true);
                }
                if n > 0 && ReadConsoleInputW(keys, &mut r, 1, &mut n) == 0 {
                    return Err(last());
                }
            }
            if Instant::now() >= end {
                return Ok(false);
            }
        }
    }

    /// The width of the window.
    pub fn columns(&self) -> Option<usize> {
        // SAFETY: plain numbers, for which all zeros is a value; the process's own handle.
        unsafe {
            let mut i: CONSOLE_SCREEN_BUFFER_INFO = std::mem::zeroed();
            if GetConsoleScreenBufferInfo(std_handle(STD_ERROR_HANDLE), &mut i) == 0 {
                return None;
            }
            usize::try_from(i32::from(i.srWindow.Right) - i32::from(i.srWindow.Left) + 1).ok()
        }
    }
}

impl Drop for RawConsole {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

/// Ctrl-C ends the command that runs, not this process. Commands do not inherit it.
pub fn survive_ctrl_c() -> io::Result<()> {
    unsafe extern "system" fn handled(event: u32) -> i32 {
        i32::from(event == CTRL_C_EVENT)
    }
    // SAFETY: the function lives as long as the program and touches nothing.
    match unsafe { SetConsoleCtrlHandler(Some(handled), 1) } {
        0 => Err(last()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_character_of_two_units_may_come_in_two_parts() {
        let mut half = None;
        assert_eq!(utf8(&[0x61, 0xE9], &mut half), "aé".as_bytes());
        assert_eq!(utf8(&[0x62, 0xD83D], &mut half), b"b");
        assert_eq!(half, Some(0xD83D));
        assert_eq!(utf8(&[0xDE00], &mut half), "😀".as_bytes());
        assert_eq!(half, None);
    }
}
