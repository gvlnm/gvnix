use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;

/// `OsStr` from the bytes of a path, as the operating system spells them (04 §6: the
/// platform's path encoding lives here; the applet works with `OsStr` bytes elsewhere).
pub fn os_from_bytes(b: &[u8]) -> &OsStr {
    OsStr::from_bytes(b)
}
