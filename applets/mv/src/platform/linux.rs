use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// A path made of raw bytes, as the operating system spells them (04 §6: the platform's
/// path encoding lives here; the applet works on `OsStr` bytes elsewhere). `run.rs` needs
/// it because `--strip-trailing-slashes` and the destination names are built by cutting
/// operand bytes at separators, exactly as GNU's `strip_trailing_slashes` (`mv.c:443-446`)
/// and `file_name_concat` (lib/filenamecat-lgpl.c) cut their char strings.
pub fn path_from_bytes(b: &[u8]) -> PathBuf {
    Path::new(OsStr::from_bytes(b)).to_path_buf()
}
