// Not the pilot: G1 only has to compile here. Windows stores arguments as UTF-16, so
// `OsStr::as_encoded_bytes` has no exact inverse; a lossy one is enough for the message
// of a list that was refused anyway (NOTES.md).
use std::ffi::OsString;

pub fn os_from_bytes(b: &[u8]) -> OsString {
    OsString::from(String::from_utf8_lossy(b).into_owned()) // lint: allow(lossy) Windows has no byte-exact OsString
}
