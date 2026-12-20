// The same as on Linux: an argument is a byte string, and a rejected one is quoted in
// GNU's words with its own bytes.
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;

/// The `OsString` whose encoded bytes are `b`.
pub fn os_from_bytes(b: &[u8]) -> OsString {
    OsString::from_vec(b.to_vec())
}
