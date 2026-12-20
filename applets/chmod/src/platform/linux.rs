use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// A path made of raw bytes, as the operating system spells them (04 §6: the platform's
/// path encoding lives here; the applet works on `OsStr` bytes elsewhere). Used to quote
/// a name held in a row (`src/text.rs`), exactly as GNU quotes `ent->fts_path`.
pub fn path_from_bytes(b: &[u8]) -> PathBuf {
    Path::new(OsStr::from_bytes(b)).to_path_buf()
}
