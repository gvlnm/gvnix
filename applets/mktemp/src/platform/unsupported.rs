use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// A path made of raw bytes (04 §6): the encoding `OsStr::as_encoded_bytes` defines.
pub fn path_from_bytes(b: &[u8]) -> PathBuf {
    // SAFETY: callers pass bytes taken from the start of a path, so no encoded unit is
    // split and the bytes round-trip through `as_encoded_bytes`.
    Path::new(unsafe { OsStr::from_encoded_bytes_unchecked(b) }).to_path_buf()
}

/// Where a file goes when neither `$TMPDIR` nor `-p` says.
pub fn fallback_tmpdir() -> Vec<u8> {
    b"/tmp".to_vec()
}
