//! The same names and numbers as `linux.rs`, for a platform with no GNU to match (G1 only
//! asks that it compiles).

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
