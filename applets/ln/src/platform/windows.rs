//! The same names as `linux.rs`, for Windows (G1 asks this only to compile: the pilot does
//! not run `ln` there; spec card §6 notes that creating a symbolic link needs privileges).
//!
//! The numbers are the glibc ones, kept so that every platform file exports the same
//! constants (04 §6). On Windows an `io::Error` carries a system error code, so a
//! synthesized `ENOTDIR` here would render the wrong `strerror`; no decision in `run.rs`
//! depends on the numbers — those use `ErrorKind`, which Rust maps from the real codes.

use gvnix_applet_api::AuthFs;
use gvnix_applet_api::prelude::*;
use std::ffi::OsStr;

/// `ENOENT` (the glibc number).
pub const ENOENT: i32 = 2;
/// `ENOTDIR` (the glibc number; see the note at the top).
pub const ENOTDIR: i32 = 20;
/// `EINVAL` (the glibc number).
pub const EINVAL: i32 = 22;
/// `ENAMETOOLONG` (the glibc number).
pub const ENAMETOOLONG: i32 = 36;
/// `EMLINK` (the glibc number).
pub const EMLINK: i32 = 31;
/// `EDQUOT` (the glibc number).
pub const EDQUOT: i32 = 122;
/// `ENOSPC` (the glibc number).
pub const ENOSPC: i32 = 28;
/// `EROFS` (the glibc number).
pub const EROFS: i32 = 30;

/// `ELOOP` (the glibc number).
pub const ELOOP: i32 = 40;

/// `PATH_MAX` here: the Windows CRT's 260 (`MAX_PATH`), which is what
/// `lib/pathmax.h` ends up with on this platform (it takes the system's
/// `PATH_MAX` when there is one).
pub const PATH_MAX: usize = 260;

/// `b` as an `OsString`. The bytes are pieces of `OsStr::as_encoded_bytes` cut at ASCII
/// `/`; without a byte API they go through UTF-8 (lossy only for names that are not
/// Unicode).
pub fn os_from_bytes(b: &[u8]) -> OsString {
    OsString::from(String::from_utf8_lossy(b).into_owned()) // lint: allow(lossy) no byte API here
}

/// The kind for `AuthFs::symlink`: Windows stores a symbolic link to a file and one to a
/// directory as different objects, so the target has to be looked at — upstream's Windows
/// `symlink` does the same (`src/uu/ln/src/ln.rs:518-526`, `src.is_dir()`).
pub fn symlink_kind(fs: &AuthFs, src: &OsStr) -> LinkKind {
    match fs.metadata(Path::new(src), true) {
        Ok(m) if m.kind == FileKind::Dir => LinkKind::Dir,
        _ => LinkKind::File,
    }
}
