// Not the pilot: G1 only has to compile here. A lossy conversion is enough for a
// rejected argument's message (NOTES.md).
use std::ffi::OsString;

pub fn os_from_bytes(b: &[u8]) -> OsString {
    OsString::from(String::from_utf8_lossy(b).into_owned())
}
