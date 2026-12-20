/// A name's bytes to a path, byte for byte (04 §10: no name is ever lossy-converted).
/// `cksum`'s tests use it to make a file whose name is not UTF-8; the core's `checksum::run`
/// uses the same idea for the names a `-c` list holds.
pub fn os_from_bytes(b: &[u8]) -> std::ffi::OsString {
    use std::os::unix::ffi::OsStringExt;
    std::ffi::OsString::from_vec(b.to_vec())
}
