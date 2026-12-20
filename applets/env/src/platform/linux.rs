// The only platform call this applet needs: turning argument bytes back into an `OsString`
// to look a `${VAR}` name up in the stage environment and to hand a split `-S` word to the
// core as an argument (`OsStr::as_encoded_bytes` has no portable inverse).
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;

/// The `OsString` whose encoded bytes are `b` — byte for byte, as the argument arrived.
pub fn os_from_bytes(b: &[u8]) -> OsString {
    OsString::from_vec(b.to_vec())
}
