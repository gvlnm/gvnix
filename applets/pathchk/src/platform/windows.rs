//! `pathchk`'s platform constants and helpers (spec card §6, 04 §6).
//!
//! Windows (spec card §6): the whole name's limit is 260. The component limit comes
//! from `statfs` like everywhere else; where the file system cannot give one, the
//! limit is skipped rather than guessed at (`NOTES.md`).

/// The whole name's limit without `-p`: 260 on Windows (spec card §6).
pub fn path_max() -> Option<usize> {
    Some(260)
}

/// `b` as an `OsString`. Windows stores names as UTF-16, so there is no lossless
/// byte-for-byte form; the lossy reading is the closest faithful one (`date`, `find`
/// and `cut` do the same, as in `applets/b2sum/src/platform/`).
pub fn os_from_bytes(b: &[u8]) -> std::ffi::OsString {
    std::ffi::OsString::from(std::string::String::from_utf8_lossy(b).into_owned())
}
