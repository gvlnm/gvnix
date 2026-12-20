//! Byte strings back to `OsString`, as on the other platforms: bytes are kept as they
//! are where the OS stores them that way, and lossily otherwise.

use std::ffi::OsString;

/// `b` as an `OsString`.
pub fn os_from_bytes(b: &[u8]) -> OsString {
    OsString::from(std::string::String::from_utf8_lossy(b).into_owned())
}
