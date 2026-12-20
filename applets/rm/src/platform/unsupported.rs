use std::ffi::OsStr;

/// `OsStr` from the bytes of a path (04 §6): the encoding `OsStr::as_encoded_bytes`
/// defines, which is what the caller's bytes came from.
pub fn os_from_bytes(b: &[u8]) -> &OsStr {
    // SAFETY: every caller passes a prefix of a path cut at a non-separator byte or at
    // the root (`upstream::clean_trailing_slashes`), so no encoded unit is split and the
    // bytes round-trip through `as_encoded_bytes`.
    unsafe { OsStr::from_encoded_bytes_unchecked(b) }
}
