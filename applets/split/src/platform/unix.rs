// The same as on Linux: an argument is a byte string, and a rejected one is quoted in
// GNU's words with its own bytes.
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;

/// The `OsString` whose encoded bytes are `b`.
pub fn os_from_bytes(b: &[u8]) -> OsString {
    OsString::from_vec(b.to_vec())
}

/// `EMFILE` and `ENFILE`: a process, or the system, with no file descriptor left.
/// `ofile_open` recovers from these by taking one back from another of its own files
/// (`split.c:1088`). glibc, the BSDs and the MSVC run-time agree on these numbers.
pub const EMFILE: i32 = 24;
/// `ENFILE`: the system-wide limit on open files.
pub const ENFILE: i32 = 23;

#[cfg(test)]
pub(crate) mod test_setup {
    //! The same as on Linux: a directory a test makes unwritable.
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    /// `chmod 555`, and whether this process was refused.
    pub fn refuse_writes(p: &Path) -> bool {
        if std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o555)).is_err() {
            return false;
        }
        std::fs::File::create(p.join("probe")).is_err()
    }
}
