use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// A path made of raw bytes (04 §6). On Windows `OsStr`'s encoded bytes are the platform's
/// wide form in a UTF-8-compatible encoding, which is what `as_encoded_bytes` returns.
pub fn path_from_bytes(b: &[u8]) -> PathBuf {
    // SAFETY: every caller passes bytes that start at the beginning of a path and cut it
    // at a component boundary; a separator byte is never part of a multi-byte encoded
    // unit, so the slice is a whole encoded path and round-trips through
    // `as_encoded_bytes` unchanged.
    Path::new(unsafe { OsStr::from_encoded_bytes_unchecked(b) }).to_path_buf()
}

/// The first `n` bytes of `p` as a path; see `path_from_bytes`.
pub fn path_prefix(p: &Path, n: usize) -> PathBuf {
    path_from_bytes(p.as_os_str().as_encoded_bytes().get(..n).unwrap_or(&[]))
}

/// An `OsString` from raw bytes (04 §6).
pub fn os_string_from_bytes(b: &[u8]) -> OsString {
    // SAFETY: every caller passes bytes that came from `as_encoded_bytes` (or from
    // slash boundaries inside such bytes), so the slice is whole encoded sequences and
    // round-trips through `as_encoded_bytes` unchanged.
    unsafe { OsString::from_encoded_bytes_unchecked(b.to_vec()) }
}
