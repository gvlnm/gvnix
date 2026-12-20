use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// A path made of raw bytes, as the operating system spells them (04 §6: the platform's
/// path encoding lives here; the applet works on `OsStr` bytes elsewhere).
pub fn path_from_bytes(b: &[u8]) -> PathBuf {
    Path::new(OsStr::from_bytes(b)).to_path_buf()
}

/// An `OsString` from raw bytes (04 §6: the platform's path encoding lives here).
pub fn os_string_from_bytes(b: &[u8]) -> OsString {
    use std::os::unix::ffi::OsStringExt;
    OsString::from_vec(b.to_vec())
}

/// The first `n` bytes of `p` as a path. `n` is a component boundary (where a `\0` would
/// end a component), so the bytes are a whole path, never part of an encoded unit.
pub fn path_prefix(p: &Path, n: usize) -> PathBuf {
    path_from_bytes(p.as_os_str().as_encoded_bytes().get(..n).unwrap_or(&[]))
}
