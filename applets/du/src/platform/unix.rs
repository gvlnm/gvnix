//! Other Unix systems: byte strings again (`std::os::unix`, not Linux-specific).

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;

/// Bytes back to an `OsString`, unchanged.
pub fn os_from_bytes(v: Vec<u8>) -> OsString {
    OsString::from_vec(v)
}
