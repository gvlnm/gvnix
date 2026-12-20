/// `errno` for a value too large or too small to represent, which is what glibc sets and
/// what GNU prints through `strerror` (`asm-generic/errno.h`).
pub const ERANGE: i32 = 34;

/// GNU's `quote()` of a string, byte-exact: the argument bytes reach `quotearg` unchanged,
/// so an invalid UTF-8 byte is quoted as an octal escape.
pub fn quote_bytes(b: &[u8]) -> String {
    use gvnix_applet_api::prelude::*;
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    quote_name(OsStr::from_bytes(b), QuoteStyle::Locale)
}

/// The bytes an argument was given: on Unix those are the bytes GNU formats, and the
/// conversions here are byte-oriented.
pub fn arg_bytes(s: &std::ffi::OsStr) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    s.as_bytes().to_vec()
}
