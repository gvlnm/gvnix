// The only platform call this applet needs: turning argument bytes back into an `OsString`
// so that a `-s STRING` value keeps every byte it arrived with (`OsStr::as_encoded_bytes`
// has no portable inverse). A separator is arbitrary bytes — `tac -s $'\xff'` splits on
// that byte — so it must not be forced through UTF-8.
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;

/// The `OsString` whose encoded bytes are `b` — byte for byte, as the argument arrived.
pub fn os_from_bytes(b: &[u8]) -> OsString {
    OsString::from_vec(b.to_vec())
}
