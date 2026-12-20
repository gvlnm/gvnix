//! `pathchk`'s platform constants and helpers (spec card §6, 04 §6).
//!
//! Linux and Android: `PATH_MAX` is 4096 (spec card §6).

/// The whole name's limit without `-p`: the platform's `PATH_MAX` (spec card §6).
/// `None` where the platform has none to give (see `unsupported.rs`); the check is
/// then skipped rather than guessed at.
pub fn path_max() -> Option<usize> {
    Some(4096)
}

/// `b` as an `OsString`, byte for byte: on Linux the OS stores file names as bytes,
/// so a component of a name is quoted exactly, invalid bytes included (as in
/// `applets/b2sum/src/platform/`).
pub fn os_from_bytes(b: &[u8]) -> std::ffi::OsString {
    use std::os::unix::ffi::OsStringExt;
    std::ffi::OsString::from_vec(b.to_vec())
}
