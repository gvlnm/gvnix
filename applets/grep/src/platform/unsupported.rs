//! Byte strings back to `OsString`. The bytes are pieces of `OsStr::as_encoded_bytes`
//! cut at ASCII `/`; without a byte API they go through UTF-8 (lossy only for names that
//! are not Unicode).

use std::ffi::OsString;

/// `b` as an `OsString`.
pub fn os_from_bytes(b: &[u8]) -> OsString {
    OsString::from(String::from_utf8_lossy(b).into_owned()) // lint: allow(lossy) no byte API here
}
