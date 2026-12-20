// The only platform call this applet needs: turning argument bytes back into an `OsString`
// to hand to the core's GNU quoting (`OsStr::as_encoded_bytes` has no portable inverse).
// A field list or unit size may be any bytes at all — `numfmt --field=$'\xad'` answers
// `invalid field value ‘\255'` — and quoting it is how that message is built.
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;

/// The `OsString` whose encoded bytes are `b` — byte for byte, as the argument arrived.
pub fn os_from_bytes(b: &[u8]) -> OsString {
    OsString::from_vec(b.to_vec())
}
