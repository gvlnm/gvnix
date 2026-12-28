//! Byte strings back to `OsString`/`OsStr` on a platform this applet never runs on
//! (04 §6: the file must exist so the module selector compiles everywhere).

use std::ffi::OsString;

/// `b` as an `OsString`.
pub fn os_from_bytes(b: &[u8]) -> OsString {
    OsString::from(String::from_utf8_lossy(b).into_owned()) // lint: allow(lossy) no byte API here
}

/// `b` as an `OsStr` (an owned copy here: no byte API).
pub fn os_ref(b: &[u8]) -> std::borrow::Cow<'_, std::ffi::OsStr> {
    std::borrow::Cow::Owned(os_from_bytes(b))
}

/// What stands between the parts of a path.
pub const SEP: u8 = b'/';

/// The root of the walk as its rows begin: `realpath`'s answer as it is.
pub fn root_bytes(p: &std::path::Path) -> Vec<u8> {
    p.as_os_str().as_encoded_bytes().to_vec()
}

/// Whether two paths of the same form name the same directory.
pub fn same_path(a: &[u8], b: &[u8]) -> bool {
    a == b
}
