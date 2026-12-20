//! Linux: every byte string is an `OsString`, and `statx` gives a birth time
//! (`FileMeta::btime`, api-0.23 and the card's §6).

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;

/// Bytes back to an `OsString`, unchanged.
pub fn os_from_bytes(v: Vec<u8>) -> OsString {
    OsString::from_vec(v)
}
