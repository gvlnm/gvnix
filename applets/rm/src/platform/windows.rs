use std::ffi::OsStr;

/// `OsStr` from the bytes of a path (04 §6). On Windows `OsStr`'s encoded bytes are the
/// platform's wide form in a UTF-8-compatible encoding, which is what `as_encoded_bytes`
/// returns.
pub fn os_from_bytes(b: &[u8]) -> &OsStr {
    // SAFETY: every caller passes a prefix of a path cut at a non-separator byte or at
    // the root (`upstream::clean_trailing_slashes`); a separator byte is never part of a
    // multi-byte encoded unit, so the slice is a whole encoded path and round-trips
    // through `as_encoded_bytes` unchanged.
    unsafe { OsStr::from_encoded_bytes_unchecked(b) }
}
