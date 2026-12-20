//! Byte strings back to `OsString` (file names are bytes here).

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;

/// `b` as an `OsString`, unchanged.
pub fn os_from_bytes(b: &[u8]) -> OsString {
    OsString::from_vec(b.to_vec())
}

/// `b` as an `OsStr`, borrowed (bytes are the OS string on Unix): find 0.2.2 asks its
/// directory handles by name without allocating one per call.
pub fn os_ref(b: &[u8]) -> std::borrow::Cow<'_, std::ffi::OsStr> {
    use std::os::unix::ffi::OsStrExt;
    std::borrow::Cow::Borrowed(std::ffi::OsStr::from_bytes(b))
}
