//! The same names and numbers as `linux.rs`. Windows paths are deferred (spec card §6):
//! nothing here is measured against a GNU that does not run on this platform, and G1 only
//! asks that it compiles. `errno.h` has `ENOENT`, `ENOTDIR` and `EINVAL` with the same
//! values as glibc and no `ELOOP` at all — 40 is glibc's, so a cycle reads the same.

use std::ffi::OsString;

/// `ENOENT` (`errno.h`).
pub const ENOENT: i32 = 2;

/// `ENOTDIR` (`errno.h`).
pub const ENOTDIR: i32 = 20;

/// `ELOOP`: no such `errno` here; glibc's number, see the note at the top.
pub const ELOOP: i32 = 40;

/// `EINVAL` (`errno.h`).
pub const EINVAL: i32 = 22;

/// `b` as an `OsString`. The bytes are pieces of `OsStr::as_encoded_bytes` cut at ASCII
/// `/`; without a byte API they go through UTF-8 (lossy only for names that are not
/// Unicode).
pub fn os_from_bytes(b: &[u8]) -> OsString {
    OsString::from(String::from_utf8_lossy(b).into_owned()) // lint: allow(lossy) no byte API here
}
