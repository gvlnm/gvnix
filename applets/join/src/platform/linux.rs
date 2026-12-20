//! Unix: every byte string is an `OsString`.

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;

/// Bytes back to an `OsString` (lossless).
pub fn os_from_bytes(v: Vec<u8>) -> OsString {
    OsString::from_vec(v)
}
