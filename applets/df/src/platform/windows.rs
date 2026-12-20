//! Windows: `df` does not run here (`AppletMeta.platforms` is `LINUX`, spec card §6);
//! this keeps the applet compiling, as `ls`'s does.

use std::ffi::OsString;

/// Bytes back to an `OsString` (the parts came from valid names).
pub fn os_from_bytes(v: Vec<u8>) -> OsString {
    OsString::from(String::from_utf8_lossy(&v).into_owned()) // lint: allow(lossy) names here are UTF-16 text
}
