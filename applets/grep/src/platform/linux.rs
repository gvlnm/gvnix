//! Byte strings back to `OsString`. The bytes are pieces of `OsStr::as_encoded_bytes`
//! cut at ASCII `/`; on Linux those bytes are the OS string.

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;

/// `b` as an `OsString`, unchanged.
pub fn os_from_bytes(b: &[u8]) -> OsString {
    OsString::from_vec(b.to_vec())
}
