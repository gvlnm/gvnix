//! Byte strings back to `OsString`: the file operands of `pr` are bytes (GNU passes them
//! to `fopen` unchanged) and need not be valid UTF-8.

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;

/// `b` as an `OsString`, byte for byte.
pub fn os_from_bytes(b: &[u8]) -> OsString {
    OsString::from_vec(b.to_vec())
}
