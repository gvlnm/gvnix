//! gvnix's icon in the Windows taskbar, for people who use no terminal: it starts
//! `gvnix serve --tray`, opens the page and stops the server. It knows nothing of the page
//! itself, and never sees its token.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(any(windows, test))]
mod picture;
#[cfg(windows)]
mod server;
#[cfg(windows)]
mod window;

#[cfg(windows)]
fn main() {
    window::main();
}

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    eprintln!("gvnix-tray: this is the icon for Windows; here use `gvnix serve --open`");
    std::process::ExitCode::FAILURE
}
