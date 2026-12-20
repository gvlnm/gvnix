// Neither Linux, nor another Unix, nor Windows: no platform answer to give, so a name is
// recovered as well as its bytes allow. Not a target of the pilot.
use std::ffi::OsString;

/// The `OsString` whose bytes are `b`, lossily.
pub fn os_from_bytes(b: &[u8]) -> OsString {
    OsString::from(String::from_utf8_lossy(b).into_owned()) // lint: allow(lossy) no platform encoding
}
