use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// The error number for a name that is too long.
pub const ENAMETOOLONG: i32 = 63;

/// Whether a symbolic link is made for a file or for a directory.
pub const LINKS_HAVE_A_KIND: bool = false;

/// A path made of raw bytes, as the operating system spells them (04 §6: the platform's
/// path encoding lives here; the applet works on `OsStr` bytes elsewhere). Every call
/// slices an existing name — at a `/`, at a `,` in an option value, or at the `=` of a
/// long option — so the bytes are a whole encoded path, never part of one unit.
pub fn path_from_bytes(b: &[u8]) -> PathBuf {
    Path::new(OsStr::from_bytes(b)).to_path_buf()
}

/// The first `n` bytes of `p` as a path; `n` is a component boundary, as `copy_dir`'s
/// `file_name_concat (src_name_in, namep, NULL)` cut is (src/copy.c:858).
pub fn path_prefix(p: &Path, n: usize) -> PathBuf {
    path_from_bytes(p.as_os_str().as_encoded_bytes().get(..n).unwrap_or(&[]))
}

/// A name that is bytes rather than a path: an extended-attribute name (api-0.90), which is
/// only ever quoted in a message. An attribute name is raw bytes on a file system that has
/// attributes, so this takes them as they are.
pub fn name_from_bytes(b: &[u8]) -> &OsStr {
    OsStr::from_bytes(b)
}
