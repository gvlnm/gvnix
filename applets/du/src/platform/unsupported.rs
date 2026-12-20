//! Platforms with neither: the same, through UTF-8.

use std::ffi::OsString;

/// Bytes back to an `OsString` (lossy for names that are not Unicode).
pub fn os_from_bytes(v: Vec<u8>) -> OsString {
    OsString::from(String::from_utf8_lossy(&v).into_owned()) // lint: allow(lossy) no byte API here
}
