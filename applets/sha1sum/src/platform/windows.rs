//! Byte strings back to `OsString`. A checksum line's name is bytes and Windows stores
//! names as UTF-16, so there is no lossless byte-for-byte form; this is the closest
//! faithful reading (`date`, `find` and `cut` do the same). The card's Platforms row says
//! ALL, which for Windows means "compiles and works for the names Windows can express".

use std::ffi::OsString;

/// `b` as an `OsString`.
pub fn os_from_bytes(b: &[u8]) -> OsString {
    OsString::from(std::string::String::from_utf8_lossy(b).into_owned())
}
