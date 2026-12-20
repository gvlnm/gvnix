// The one platform call this applet's args make: turning argument bytes back into an
// `OsString` to hand to the core's GNU quoting (`OsStr::as_encoded_bytes` has no portable
// inverse). Below is the file system a unit test sets up, which no run touches.
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;

/// The `OsString` whose encoded bytes are `b` — byte for byte, as the arguments arrived.
pub fn os_from_bytes(b: &[u8]) -> OsString {
    OsString::from_vec(b.to_vec())
}
