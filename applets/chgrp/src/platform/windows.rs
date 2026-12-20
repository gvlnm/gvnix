use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// A path made of raw bytes (04 §6). On Windows `OsStr`'s encoded bytes are the
/// platform's wide form in a UTF-8-compatible encoding, which is what
/// `as_encoded_bytes` returns.
///
/// `chgrp` is UNIX-only (spec card §6, and `AppletMeta.platforms` says so): the core
/// refuses it before `run()` is reached. This file exists so the crate compiles on every
/// target (G1), and the one thing it must compile is the name quoting of `src/text.rs`.
pub fn path_from_bytes(b: &[u8]) -> PathBuf {
    // SAFETY: callers pass bytes taken from a path (`Value::as_bytes` of a `Path`
    // field), so the bytes are a whole encoded path and round-trip through
    // `as_encoded_bytes` unchanged.
    Path::new(unsafe { OsStr::from_encoded_bytes_unchecked(b) }).to_path_buf()
}
