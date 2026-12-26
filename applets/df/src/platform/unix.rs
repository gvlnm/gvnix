//! Unix as elsewhere: the same byte-string names. `df` is not *declared* to work here
//! (`AppletMeta.platforms` is `LINUX`, spec card §6), but it compiles and behaves the same.
//!
//! The mount table (`/proc/self/mountinfo`) and the usage counters (`statfs`) are the
//! core's — `RunCtx::mounts` and `RunCtx::statfs` (docs/04 §0 row 0.46), which are also
//! what the test fakes reach. What is left here is turning the mount table's byte strings
//! into paths, which is what a file name is made of on this platform.

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;

/// Bytes back to an `OsString` (lossless).
pub fn os_from_bytes(v: Vec<u8>) -> OsString {
    OsString::from_vec(v)
}

/// Whether a mount point names a place.
pub fn is_rooted(p: &[u8]) -> bool {
    p.first() == Some(&b'/')
}

/// `None`: GNU's rule for device names decides.
pub fn remote(_device: &[u8]) -> Option<bool> {
    None
}
