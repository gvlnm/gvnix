/// A name's bytes to a path, lossily: no byte-exact names off the supported platforms.
pub fn os_from_bytes(b: &[u8]) -> std::ffi::OsString {
    String::from_utf8_lossy(b).into_owned().into() // lint: allow(lossy) harness only
}
