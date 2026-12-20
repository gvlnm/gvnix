// The only platform call this applet needs: turning argument bytes back into an `OsString`
// to hand to the core's GNU quoting (`OsStr::as_encoded_bytes` has no portable inverse).
// Terminals are the core's (`gvnix_applet_api::term`), never `libc`/`std::os` here (card §1).
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;

/// The `OsString` whose encoded bytes are `b` — byte for byte, as the arguments arrived.
pub fn os_from_bytes(b: &[u8]) -> OsString {
    OsString::from_vec(b.to_vec())
}
