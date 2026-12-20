use gvnix_applet_api::prelude::*;

/// GNU's `quote()` of a string. This platform has no byte-oriented argv — the core
/// holds UTF-16 — so an operand that is not valid UTF-8 reaches the message as text,
/// which no reference run can contradict.
pub fn quote_bytes(b: &[u8]) -> String {
    // lint: allow(lossy) no byte argv on this platform; see applets/expr/NOTES.md
    quote_arg(&String::from_utf8_lossy(b))
}

/// The bytes of an operand, from the UTF-16 the core carries.
pub fn os_bytes(s: &std::ffi::OsStr) -> Vec<u8> {
    // lint: allow(lossy) no byte argv on this platform; see applets/expr/NOTES.md
    s.to_string_lossy().into_owned().into_bytes()
}
