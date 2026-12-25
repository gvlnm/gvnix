use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// The error number for a name that is too long.
pub const ENAMETOOLONG: i32 = 36;

/// Whether a symbolic link is made for a file or for a directory.
pub const LINKS_HAVE_A_KIND: bool = false;

/// A path made of raw bytes (04 §6). On Windows `OsStr`'s encoded bytes are the platform's
/// wide form in a UTF-8-compatible encoding, which is what `as_encoded_bytes` returns.
pub fn path_from_bytes(b: &[u8]) -> PathBuf {
    // SAFETY: every caller passes bytes cut out of an existing name at a separator or at
    // an ASCII punctuation byte (`/`, `,`, `=`); neither is part of a multi-byte encoded
    // unit, so the slice is a whole encoded path and round-trips unchanged.
    Path::new(unsafe { OsStr::from_encoded_bytes_unchecked(b) }).to_path_buf()
}

/// The first `n` bytes of `p` as a path; see `path_from_bytes`.
pub fn path_prefix(p: &Path, n: usize) -> PathBuf {
    path_from_bytes(p.as_os_str().as_encoded_bytes().get(..n).unwrap_or(&[]))
}

/// A name that is bytes rather than a path: an extended-attribute name (api-0.90), which is
/// only ever quoted in a message. This platform has none — `AuthFs::xattrs` answers
/// `Unsupported` — so `Copier::copy_attr` stops at its `Err` arm and no name reaches this;
/// it exists so that code compiles here.
pub fn name_from_bytes(b: &[u8]) -> &OsStr {
    // SAFETY: unreachable, as the attribute list of every file here is an error (above), so
    // no bytes that are not an encoded `OsStr` are ever passed.
    unsafe { OsStr::from_encoded_bytes_unchecked(b) }
}
