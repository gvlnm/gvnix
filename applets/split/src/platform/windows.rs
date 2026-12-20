// Not the pilot: G1 only has to compile here. Windows stores arguments as UTF-16, so
// `OsStr::as_encoded_bytes` has no exact inverse; a lossy one is enough for a rejected
// argument's message (NOTES.md).
use std::ffi::OsString;

pub fn os_from_bytes(b: &[u8]) -> OsString {
    OsString::from(String::from_utf8_lossy(b).into_owned())
}

/// `EMFILE` and `ENFILE`: a process, or the system, with no file descriptor left.
/// `ofile_open` recovers from these by taking one back from another of its own files
/// (`split.c:1088`). glibc, the BSDs and the MSVC run-time agree on these numbers.
pub const EMFILE: i32 = 24;
/// `ENFILE`: the system-wide limit on open files.
pub const ENFILE: i32 = 23;

#[cfg(test)]
pub(crate) mod test_setup {
    //! A test's file system set-up. This platform is never asked to refuse a write.
    use std::path::Path;

    pub fn refuse_writes(_p: &Path) -> bool {
        false
    }
}
