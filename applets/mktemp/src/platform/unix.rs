use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// A path made of raw bytes; see `linux.rs`.
pub fn path_from_bytes(b: &[u8]) -> PathBuf {
    Path::new(OsStr::from_bytes(b)).to_path_buf()
}

/// Where a file goes when neither `$TMPDIR` nor `-p` says.
pub fn fallback_tmpdir() -> Vec<u8> {
    b"/tmp".to_vec()
}
