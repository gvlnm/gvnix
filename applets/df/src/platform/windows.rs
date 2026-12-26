//! Windows: the drives come from the core (`RunCtx::mounts`); their names are `C:\` and
//! `\\server\share`, not paths that begin with `/`.

use std::ffi::OsString;

/// Bytes back to an `OsString` (the parts came from valid names).
pub fn os_from_bytes(v: Vec<u8>) -> OsString {
    OsString::from(String::from_utf8_lossy(&v).into_owned()) // lint: allow(lossy) names here are UTF-16 text
}

/// Whether a mount point names a place: `C:\…`, `\\…`, or `/…` of a test's table.
pub fn is_rooted(p: &[u8]) -> bool {
    p.first() == Some(&b'/') || p.starts_with(b"\\\\") || p.get(1..3) == Some(b":\\")
}

/// A drive is `C:` here, which is no server's name: a share begins with `\\`.
pub fn remote(device: &[u8]) -> Option<bool> {
    match device {
        [_, b':'] => Some(false),
        d if d.starts_with(b"\\\\") => Some(true),
        _ => None,
    }
}
