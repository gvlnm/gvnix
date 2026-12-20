use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// A path made of raw bytes (04 §6). On Windows `OsStr`'s encoded bytes are the platform's
/// wide form in a UTF-8-compatible encoding, which is what `as_encoded_bytes` returns.
pub fn path_from_bytes(b: &[u8]) -> PathBuf {
    // SAFETY: every caller passes bytes taken from the start of a path (an argument, a
    // `$TMPDIR` value, or such bytes with ASCII letters substituted for the X's), so no
    // encoded unit is split and the bytes round-trip through `as_encoded_bytes`.
    Path::new(unsafe { OsStr::from_encoded_bytes_unchecked(b) }).to_path_buf()
}
