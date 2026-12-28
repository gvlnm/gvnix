//! The icon, its menu, and the hidden window that Windows sends their messages to.

use crate::server::{News, Server};
use std::cell::RefCell;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt as _;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, ERROR_INSUFFICIENT_BUFFER, GetLastError, HWND, LPARAM, LRESULT, POINT,
    WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
use windows_sys::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_WARNING, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "gvnix-tray";
const RELEASES: &str = "https://github.com/gvlnm/gvnix/releases";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// Handed on to the server, for a computer whose only user is always an administrator.
pub const ALLOW_ROOT: &str = "--allow-root";

/// From the icon.
const WM_ICON: u32 = WM_APP;
/// From a second start of this program, or the menu: open the page.
const WM_OPEN: u32 = WM_APP + 1;
/// From the server's thread: `wParam` is the start's number, `lParam` a `Box<News>`.
const WM_NEWS: u32 = WM_APP + 2;

const OPEN: usize = 1;
const TOGGLE: usize = 2;
const AT_LOGIN: usize = 3;
const ABOUT: usize = 4;
const QUIT: usize = 5;
const TERMINAL: usize = 6;
const SETTINGS: usize = 7;

#[derive(Default)]
struct App {
    server: Option<Server>,
    /// Counts the starts, so that news of a server that was stopped is not taken for the next's.
    start: usize,
    ready: bool,
    /// Why the server is not running, when nobody stopped it.
    why: Option<String>,
    icons: [HICON; 2],
    /// Windows' "the taskbar is new" message: the icon must be added again.
    taskbar: u32,
}

thread_local! {
    static APP: RefCell<App> = RefCell::default();
}

/// Never across a call that shows a window: Windows sends messages to us meanwhile, and they
/// need it too.
fn app<R>(f: impl FnOnce(&mut App) -> R) -> R {
    APP.with_borrow_mut(f)
}

fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

/// Copies a text into a field of fixed size, cut to fit.
fn put(field: &mut [u16], s: &str) {
    field.fill(0);
    let room = field.len() - 1;
    let mut n = 0;
    for c in s.chars() {
        let mut b = [0; 2];
        let u = c.encode_utf16(&mut b);
        if n + u.len() > room {
            break;
        }
        field[n..n + u.len()].copy_from_slice(u);
        n += u.len();
    }
}

/// Whether this program was started with the argument.
pub fn given(arg: &str) -> bool {
    std::env::args_os().skip(1).any(|a| a == arg)
}

pub fn main() {
    let at_login = given("--at-login");
    let (class, title) = (wide(CLASS), wide("gvnix"));
    // SAFETY: plain calls with NUL-ended names; the mutex stays open until this process ends.
    unsafe {
        SetProcessDPIAware();
        // freed after the question below: freeing may change the answer
        let name = wide(r"Local\gvnix-tray");
        let lock = CreateMutexW(null(), 0, name.as_ptr());
        let taken = GetLastError() == ERROR_ALREADY_EXISTS;
        let w = FindWindowW(class.as_ptr(), null());
        // where Windows gives no lock, the other icon's window has to do
        if taken || lock.is_null() && !w.is_null() {
            if !w.is_null() && !at_login {
                // the click was here, so only we may let the page come to the front
                AllowSetForegroundWindow(ASFW_ANY);
                PostMessageW(w, WM_OPEN, 0, 0);
            }
            return;
        }
        let me = GetModuleHandleW(null());
        let wc = WNDCLASSW {
            lpfnWndProc: Some(on_message),
            hInstance: me,
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassW(&wc);
        let size = GetSystemMetrics(SM_CXSMICON).max(16);
        app(|a| {
            a.icons = [icon(size, false), icon(size, true)];
            a.taskbar = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
        });
        // an ordinary window that is never shown: one for messages only does not hear of a new
        // taskbar
        let w = CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            me,
            null(),
        );
        if w.is_null() {
            return;
        }
        show_icon(w, NIM_ADD, None);
        start(w, !at_login);
        let mut m = std::mem::zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&m);
        }
    }
}

fn icon(size: i32, running: bool) -> HICON {
    let pixels = crate::picture::draw(size as usize, running);
    // no part is masked: the pixels have their own transparency. Lines are of whole 16 bits
    let mask = vec![0u8; (size as usize).div_ceil(16) * 2 * size as usize];
    // SAFETY: both bitmaps get as many bytes as their size says; the icon copies them.
    unsafe {
        let i = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: CreateBitmap(size, size, 1, 1, mask.as_ptr().cast()),
            hbmColor: CreateBitmap(size, size, 1, 32, pixels.as_ptr().cast()),
        };
        let h = CreateIconIndirect(&i);
        DeleteObject(i.hbmMask);
        DeleteObject(i.hbmColor);
        h
    }
}

/// Adds, changes or removes the icon; `say` shows a message beside it.
fn show_icon(w: HWND, how: u32, say: Option<&str>) {
    // SAFETY: a structure of numbers, all of which may be 0; its size is set.
    unsafe {
        let mut d: NOTIFYICONDATAW = std::mem::zeroed();
        d.cbSize = size_of_val(&d) as u32;
        d.hWnd = w;
        d.uID = 1;
        d.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        d.uCallbackMessage = WM_ICON;
        let (icon, tip) = app(|a| match (&a.server, a.ready) {
            (Some(_), true) => (a.icons[1], "gvnix"),
            (Some(_), false) => (a.icons[0], "gvnix: starting"),
            (None, _) => (a.icons[0], "gvnix: stopped"),
        });
        d.hIcon = icon;
        put(&mut d.szTip, tip);
        if let Some(s) = say {
            d.uFlags |= NIF_INFO;
            d.dwInfoFlags = NIIF_WARNING;
            put(&mut d.szInfoTitle, "gvnix has stopped");
            put(&mut d.szInfo, s);
        }
        Shell_NotifyIconW(how, &d);
    }
}

fn start(w: HWND, open: bool) {
    let n = app(|a| {
        a.start += 1;
        a.ready = false;
        a.why = None;
        a.start
    });
    let to = w as usize;
    let r = Server::start(open, move |news| {
        let news = Box::into_raw(Box::new(news));
        // SAFETY: the window's thread takes the box; when the window is gone, we do.
        unsafe {
            if PostMessageW(to as HWND, WM_NEWS, n, news as LPARAM) == 0 {
                drop(Box::from_raw(news));
            }
        }
    });
    match r {
        Ok(s) => {
            // SAFETY: a plain call; the browser it opens may come to the front.
            unsafe { AllowSetForegroundWindow(s.id()) };
            app(|a| a.server = Some(s));
            show_icon(w, NIM_MODIFY, None);
        }
        Err(e) => stopped(w, Some(e)),
    }
}

/// The server is gone; `why` when nobody asked for it.
fn stopped(w: HWND, why: Option<String>) {
    let why = why.map(|y| {
        y.trim_start_matches("gvnix: ")
            .trim_start_matches("serve: ")
            .to_string()
    });
    app(|a| {
        a.server = None;
        a.ready = false;
        a.why = why.clone();
    });
    show_icon(w, NIM_MODIFY, why.as_deref());
}

fn open(w: HWND) {
    let there = app(|a| {
        a.server.as_mut().map(|s| {
            // SAFETY: a plain call, as in `start`.
            unsafe { AllowSetForegroundWindow(s.id()) };
            s.open();
        })
    });
    if there.is_none() {
        start(w, true);
    }
}

fn settings(w: HWND) {
    if app(|a| a.server.is_none()) {
        start(w, false);
    }
    app(|a| {
        if let Some(s) = &mut a.server {
            // SAFETY: a plain call, as in `start`.
            unsafe { AllowSetForegroundWindow(s.id()) };
            s.settings();
        }
    });
}

fn stop() {
    if let Some(s) = app(|a| {
        // what it still tells is of no interest
        a.start += 1;
        a.server.take()
    }) {
        s.stop();
    }
}

fn menu(w: HWND) {
    let (running, why) = app(|a| (a.server.is_some(), a.why.clone()));
    // SAFETY: the menu is ours, its texts end with a NUL and are copied.
    let chosen = unsafe {
        let m = CreatePopupMenu();
        let add = |flags: u32, id: usize, s: &str| {
            AppendMenuW(m, flags, id, wide(s).as_ptr());
        };
        if let Some(y) = why {
            // `&` would underline the next letter
            let mut line: String = y.chars().take(90).collect();
            if line.len() < y.len() {
                line.push('…');
            }
            add(MF_GRAYED, 0, &line.replace('&', "&&"));
            add(MF_SEPARATOR, 0, "");
        }
        add(0, OPEN, "&Open gvnix");
        SetMenuDefaultItem(m, OPEN as u32, 0);
        add(0, TERMINAL, "Open a &terminal");
        add(0, SETTINGS, "S&ettings…");
        add(0, TOGGLE, if running { "&Stop" } else { "&Start" });
        add(MF_SEPARATOR, 0, "");
        if from_store() {
            add(0, AT_LOGIN, "Start when I &log in…");
        } else {
            let tick = if starts_at_login() { MF_CHECKED } else { 0 };
            add(tick, AT_LOGIN, "Start when I &log in");
        }
        add(0, ABOUT, "&About gvnix");
        add(MF_SEPARATOR, 0, "");
        add(0, QUIT, "&Quit");
        let mut p = POINT { x: 0, y: 0 };
        GetCursorPos(&mut p);
        // both calls around it are what makes the menu close on a click elsewhere
        SetForegroundWindow(w);
        let c = TrackPopupMenu(
            m,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
            p.x,
            p.y,
            0,
            w,
            null(),
        );
        PostMessageW(w, WM_NULL, 0, 0);
        DestroyMenu(m);
        c as usize
    };
    if chosen != 0 {
        // SAFETY: a message to our own window.
        unsafe { PostMessageW(w, WM_COMMAND, chosen, 0) };
    }
}

/// Installed by the Microsoft Store. Windows then keeps what we write to the registry to
/// ourselves, so a start at login is set in Windows' own list (the package's `startupTask`).
fn from_store() -> bool {
    let mut n = 0;
    // SAFETY: with no buffer the call only writes the length needed.
    let r = unsafe { GetCurrentPackageFullName(&mut n, null_mut()) };
    r == ERROR_INSUFFICIENT_BUFFER
}

fn at_login_command() -> Option<Vec<u16>> {
    let exe = std::env::current_exe().ok()?;
    let more = if given(ALLOW_ROOT) {
        format!(" {ALLOW_ROOT}")
    } else {
        String::new()
    };
    Some(wide(format!("\"{}\" --at-login{more}", exe.to_str()?)))
}

/// Whether Windows starts this very file at login.
fn starts_at_login() -> bool {
    let mut b = [0u16; 1024];
    let mut n = size_of_val(&b) as u32;
    // SAFETY: `b` has the size given; the call ends the text with a NUL.
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(RUN_KEY).as_ptr(),
            wide("gvnix").as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            b.as_mut_ptr().cast(),
            &mut n,
        )
    };
    r == 0 && at_login_command().is_some_and(|c| b.starts_with(&c))
}

fn set_at_login(on: bool) -> bool {
    let (key, name) = (wide(RUN_KEY), wide("gvnix"));
    let Some(c) = at_login_command() else {
        return false;
    };
    // SAFETY: NUL-ended names and a value of the size given.
    let r = unsafe {
        if on {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                REG_SZ,
                c.as_ptr().cast(),
                size_of_val(&c[..]) as u32,
            )
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr())
        }
    };
    r == 0
}

fn ask(text: &str, kind: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
    // SAFETY: NUL-ended texts, no owner window.
    unsafe {
        MessageBoxW(
            null_mut(),
            wide(text).as_ptr(),
            wide("gvnix").as_ptr(),
            kind | MB_SETFOREGROUND,
        )
    }
}

fn about() {
    let text = format!(
        "gvnix {}\n\nUnix commands and a page to use them in your browser. The page works only \
         on this computer, and changes nothing unless you ask.\n\n\
         Free software: GPL-3.0-or-later, without any warranty.\n{RELEASES}\n\n\
         Open the releases page now?",
        env!("CARGO_PKG_VERSION")
    );
    if ask(&text, MB_YESNO | MB_DEFBUTTON2) == IDYES {
        let _ = gvnix_sys::open_for_user(RELEASES);
    }
}

unsafe extern "system" fn on_message(w: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_ICON => match lp as u32 {
            WM_LBUTTONDBLCLK => open(w),
            WM_RBUTTONUP | WM_CONTEXTMENU => menu(w),
            _ => {}
        },
        WM_OPEN => open(w),
        WM_NEWS => {
            // SAFETY: made by `start` for this message alone.
            let news = unsafe { Box::from_raw(lp as *mut News) };
            if app(|a| a.start) == wp {
                match *news {
                    News::Ready => {
                        app(|a| a.ready = true);
                        show_icon(w, NIM_MODIFY, None);
                    }
                    News::Ended(why) => stopped(
                        w,
                        Some(why.unwrap_or_else(|| "the server ended by itself".into())),
                    ),
                }
            }
        }
        WM_COMMAND => match wp & 0xFFFF {
            OPEN => open(w),
            SETTINGS => settings(w),
            TERMINAL => {
                if let Err(e) = crate::server::terminal() {
                    ask(&e, MB_ICONWARNING);
                }
            }
            TOGGLE if app(|a| a.server.is_some()) => {
                stop();
                stopped(w, None);
            }
            TOGGLE => start(w, false),
            AT_LOGIN if from_store() => {
                let _ = gvnix_sys::open_for_user("ms-settings:startupapps");
            }
            AT_LOGIN => {
                if !set_at_login(!starts_at_login()) {
                    ask("Windows did not accept the change.", MB_ICONWARNING);
                }
            }
            ABOUT => about(),
            QUIT => {
                // SAFETY: our own window.
                unsafe { DestroyWindow(w) };
            }
            _ => {}
        },
        WM_DESTROY => {
            show_icon(w, NIM_DELETE, None);
            stop();
            // SAFETY: ends the loop in `main`.
            unsafe { PostQuitMessage(0) };
        }
        _ if m != 0 && m == app(|a| a.taskbar) => show_icon(w, NIM_ADD, None),
        // SAFETY: the message as it came.
        _ => return unsafe { DefWindowProcW(w, m, wp, lp) },
    }
    0
}
