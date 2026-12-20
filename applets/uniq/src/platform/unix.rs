/// An `OsString` from the bytes of a name: on unix a name *is* a byte string, which is
/// what `uniq` reads (its operands arrive as `OsString`s, and a diagnostic quotes the
/// bytes as typed), so nothing is interpreted here.
pub fn os_from_bytes(b: &[u8]) -> std::ffi::OsString {
    use std::os::unix::ffi::OsStringExt;
    std::ffi::OsString::from_vec(b.to_vec())
}
