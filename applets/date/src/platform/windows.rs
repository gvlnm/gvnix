//! Byte strings back to `OsString`. Windows names are UTF-16; the bytes of a `-f` line
//! have no lossless byte-for-byte form there, so this is the closest faithful reading
//! (`find` does the same). `run()` only uses it on Unix-shaped systems in the pilot.

use std::ffi::OsString;

/// `b` as an `OsString`.
pub fn os_from_bytes(b: &[u8]) -> OsString {
    OsString::from(std::string::String::from_utf8_lossy(b).into_owned())
}
