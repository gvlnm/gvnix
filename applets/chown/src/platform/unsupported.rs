use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// A path made of raw bytes (04 §6): the encoding `OsStr::as_encoded_bytes` defines.
/// See `windows.rs` for why `chown` never runs anywhere else.
pub fn path_from_bytes(b: &[u8]) -> PathBuf {
    // SAFETY: callers pass bytes taken from a path (`Value::as_bytes` of a `Path`
    // field), so they round-trip through `as_encoded_bytes` unchanged.
    Path::new(unsafe { OsStr::from_encoded_bytes_unchecked(b) }).to_path_buf()
}
