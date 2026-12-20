// Not the pilot: G1 only has to compile here. Windows stores an `OsString` as UTF-16, and
// `OsStr::as_encoded_bytes` spells an unpaired surrogate in a private encoding, so the
// inverse is the unchecked one. Every caller passes bytes taken out of an argument with
// `as_encoded_bytes` and cut only between whole units of it — the `-S` parser never splits
// a run of non-ASCII bytes (see `src/upstream/string_parser.rs`).
use std::ffi::OsString;

/// The `OsString` whose encoded bytes are `b`.
pub fn os_from_bytes(b: &[u8]) -> OsString {
    // SAFETY: `b` is a run of whole encoded units of an argument's `as_encoded_bytes`,
    // which is the documented precondition of this call.
    unsafe { OsString::from_encoded_bytes_unchecked(b.to_vec()) }
}
