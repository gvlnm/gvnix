//! Windows: names are UTF-16 there, so a byte string can only come back through UTF-8.
//! `st_blocks` does not exist either: `du` on Windows reports no device usage (NOTES.md).

use std::ffi::OsString;

/// Bytes back to an `OsString` (lossy for names that are not Unicode).
pub fn os_from_bytes(v: Vec<u8>) -> OsString {
    OsString::from(String::from_utf8_lossy(&v).into_owned()) // lint: allow(lossy) no byte API here
}
