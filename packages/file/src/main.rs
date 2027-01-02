//! The package `file`, for Linux. Elsewhere the program only says so: the crates that it needs are
//! not compiled there, as one of them wants an assembler of that system.

#[cfg(target_os = "linux")]
mod linux;

#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    linux::main()
}

#[cfg(not(target_os = "linux"))]
fn main() -> std::process::ExitCode {
    eprintln!("gvnix-file: made for Linux only so far");
    std::process::ExitCode::FAILURE
}
