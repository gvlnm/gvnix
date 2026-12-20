use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// A path made of raw bytes (04 §6). On Windows `OsStr`'s encoded bytes are the platform's
/// wide form in a UTF-8-compatible encoding, which is what `as_encoded_bytes` returns.
pub fn path_from_bytes(b: &[u8]) -> PathBuf {
    // SAFETY: every caller passes bytes that start at the beginning of a path and cut it
    // only at a separator (`strip_trailing_slashes`, `last_component`, `file_name_concat`),
    // and a separator byte is never part of a multi-byte encoded unit, so the slice is a
    // whole encoded path and round-trips through `as_encoded_bytes` unchanged.
    Path::new(unsafe { OsStr::from_encoded_bytes_unchecked(b) }).to_path_buf()
}
