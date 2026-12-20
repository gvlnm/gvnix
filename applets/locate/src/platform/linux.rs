use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// A path made of raw bytes, as the operating system spells them (04 §6: the platform's path
/// encoding lives here; the applet works on `OsStr` bytes everywhere else). Every call names
/// a whole path — a `-d` element, a database directory, or a path read back from the
/// database — and never a slice of one, so the bytes are a whole encoded path.
pub fn path_from_bytes(b: &[u8]) -> PathBuf {
    Path::new(OsStr::from_bytes(b)).to_path_buf()
}
