//! Byte strings back to `OsString`/`OsStr` (file names are bytes here): 04 §6's platform
//! seam. The walk keeps paths as `Vec<u8>` (plocate's concatenation must survive `//` and
//! non-UTF-8 names), so every call into `AuthFs` converts at this boundary.

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;

/// `b` as an `OsString`, unchanged.
pub fn os_from_bytes(b: &[u8]) -> OsString {
    OsString::from_vec(b.to_vec())
}

/// `b` as an `OsStr`, borrowed (bytes are the OS string on Unix).
pub fn os_ref(b: &[u8]) -> std::borrow::Cow<'_, std::ffi::OsStr> {
    use std::os::unix::ffi::OsStrExt;
    std::borrow::Cow::Borrowed(std::ffi::OsStr::from_bytes(b))
}
