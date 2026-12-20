//! `pathchk`'s platform constants and helpers (spec card §6, 04 §6).
//!
//! An unsupported platform: no `PATH_MAX` constant to give, so the whole-name length
//! check is skipped rather than guessed at; the component limit still comes from
//! `statfs` where the platform has one.

/// The whole name's limit without `-p`: none on an unsupported platform, so the
/// check that needs it is skipped (see `src/upstream/pathchk.rs`).
pub fn path_max() -> Option<usize> {
    None
}

/// `b` as an `OsString`, lossily where the platform cannot store the bytes as they
/// are (as in `applets/b2sum/src/platform/`).
pub fn os_from_bytes(b: &[u8]) -> std::ffi::OsString {
    std::ffi::OsString::from(std::string::String::from_utf8_lossy(b).into_owned())
}
