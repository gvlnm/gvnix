// The one platform call this applet's run makes: turning argument bytes back into an
// `OsString` to hand to the core's GNU quoting (`OsStr::as_encoded_bytes` has no portable
// inverse). Below is the file system a unit test sets up, which no run touches.
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;

/// The `OsString` whose encoded bytes are `b` — byte for byte, as the arguments arrived.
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
    //! The file system a unit test sets up. Its calls are the file system itself, not a
    //! run's (`ctx.fs()` and `io` never see them), so they are outside the 04 §5 rule.
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    /// Make `p` a directory that will not take a new file, as `chmod 555` does, so a test
    /// can ask what the reference does when the file system answers `EACCES`. False when
    /// this process cannot be refused — it runs as root, or the mode did not take — which
    /// is when that case has nothing to check.
    pub fn refuse_writes(p: &Path) -> bool {
        if std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o555)).is_err() {
            return false;
        }
        std::fs::File::create(p.join("probe")).is_err()
    }
}
