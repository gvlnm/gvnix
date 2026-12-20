/// An `OsString` from the bytes of a name. Windows names are UTF-16, and the contract
/// carries an `OsString`'s bytes through `as_encoded_bytes`, so this is the inverse of that
/// where the bytes are UTF-8; bytes that are not are carried through lossily. (`wc` on
/// Windows is a M-later concern; what matters here is that the byte-level counting and the
/// names round-trip.)
pub fn os_from_bytes(b: &[u8]) -> std::ffi::OsString {
    std::ffi::OsString::from(String::from_utf8_lossy(b).into_owned())
}
