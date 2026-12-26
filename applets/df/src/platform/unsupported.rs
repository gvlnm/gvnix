//! Any other system: byte strings are not file names here.

use std::ffi::OsString;

/// Bytes back to an `OsString` from their UTF-8 text.
pub fn os_from_bytes(v: Vec<u8>) -> OsString {
    OsString::from(String::from_utf8_lossy(&v).into_owned()) // lint: allow(lossy) no byte-exact names here
}

/// Whether a mount point names a place.
pub fn is_rooted(p: &[u8]) -> bool {
    p.first() == Some(&b'/')
}

/// `None`: GNU's rule for device names decides.
pub fn remote(_device: &[u8]) -> Option<bool> {
    None
}
