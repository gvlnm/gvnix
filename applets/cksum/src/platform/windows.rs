/// A name's bytes to a path, lossily: the Windows harness has no byte-exact names (04 §10).
pub fn os_from_bytes(b: &[u8]) -> std::ffi::OsString {
    String::from_utf8_lossy(b).into_owned().into() // lint: allow(lossy) harness only
}
