/// An `OsString` from the bytes of a name. On unix a name *is* a byte string, which is
/// what `wc` reads (operands arrive as `OsString`s, and a `--files0-from` list is NUL-
/// separated bytes), so nothing is interpreted here.
pub fn os_from_bytes(b: &[u8]) -> std::ffi::OsString {
    use std::os::unix::ffi::OsStringExt;
    std::ffi::OsString::from_vec(b.to_vec())
}
