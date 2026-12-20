use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// A path made of raw bytes (04 §6): the encoding `OsStr::as_encoded_bytes` defines.
pub fn path_from_bytes(b: &[u8]) -> PathBuf {
    // SAFETY: callers pass bytes from the start of a path, cut at a component boundary
    // (lib/mkancesdirs.c:106), so no encoded unit is split and the bytes round-trip.
    Path::new(unsafe { OsStr::from_encoded_bytes_unchecked(b) }).to_path_buf()
}

/// The first `n` bytes of `p` as a path; see `path_from_bytes`.
pub fn path_prefix(p: &Path, n: usize) -> PathBuf {
    path_from_bytes(p.as_os_str().as_encoded_bytes().get(..n).unwrap_or(&[]))
}
