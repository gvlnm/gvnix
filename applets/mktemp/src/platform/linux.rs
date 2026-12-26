use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// A path made of raw bytes, as the operating system spells them (04 §6: the platform's
/// path encoding lives here; the applet works on bytes elsewhere, because GNU reads,
/// creates and quotes a TEMPLATE as bytes).
pub fn path_from_bytes(b: &[u8]) -> PathBuf {
    Path::new(OsStr::from_bytes(b)).to_path_buf()
}

/// Where a file goes when neither `$TMPDIR` nor `-p` says.
pub fn fallback_tmpdir() -> Vec<u8> {
    b"/tmp".to_vec()
}
