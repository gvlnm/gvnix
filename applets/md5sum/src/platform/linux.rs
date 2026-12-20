//! Byte strings back to `OsString`/`Path`: the file name a checksum line names is bytes
//! (GNU unescapes it in place and `fopen`s it), and it need not be valid UTF-8.

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;

/// `b` as an `OsString`, byte for byte.
pub fn os_from_bytes(b: &[u8]) -> OsString {
    OsString::from_vec(b.to_vec())
}
