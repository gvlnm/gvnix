//! Byte strings back to `OsString`, for the same reason as `linux.rs`.

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;

/// `b` as an `OsString`, unchanged.
pub fn os_from_bytes(b: &[u8]) -> OsString {
    OsString::from_vec(b.to_vec())
}
