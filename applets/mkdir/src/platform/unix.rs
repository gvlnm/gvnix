use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// A path made of raw bytes, as the operating system spells them (04 §6: the platform's
/// path encoding lives here; the applet works on `OsStr` bytes elsewhere).
pub fn path_from_bytes(b: &[u8]) -> PathBuf {
    Path::new(OsStr::from_bytes(b)).to_path_buf()
}

/// The first `n` bytes of `p` as a path. `n` is a component boundary — the place GNU's
/// `mkancesdirs` writes its temporary `'\0'` (lib/mkancesdirs.c:106) — so the bytes are a
/// whole path, never part of an encoded unit.
pub fn path_prefix(p: &Path, n: usize) -> PathBuf {
    path_from_bytes(p.as_os_str().as_encoded_bytes().get(..n).unwrap_or(&[]))
}
