use std::path::PathBuf;

/// A path made of raw bytes (04 §6). Card §6 keeps `locate` Linux-only in the pilot — the
/// applet's `platforms` says so, and the core does not run it here — but this still has to
/// compile, and the bytes handed to it are paths read back out of a database, which need not
/// be a valid encoded `OsStr` on this platform. A lossy conversion is the one that cannot
/// fail, and no real run reaches it.
pub fn path_from_bytes(b: &[u8]) -> PathBuf {
    PathBuf::from(String::from_utf8_lossy(b).into_owned())
}
