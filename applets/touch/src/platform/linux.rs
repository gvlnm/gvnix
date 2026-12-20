use std::path::PathBuf;

/// The platform path of the file associated with standard output, as upstream's
/// `pathbuf_from_stdout` takes it (`src/uu/touch/src/platform/unix.rs`, which answers
/// `/dev/stdout` everywhere but Android, where it answers `/proc/self/fd/1`).
///
/// The reference does not need a path: `touch -` calls `futimens (STDOUT_FILENO)`
/// (`touch.c:128`, `:157-159`), and the core has no such call on a stage's output port
/// (CONTRACT_REQUEST.md, section 1).
pub fn stdout_path() -> Option<PathBuf> {
    Some(PathBuf::from("/dev/stdout"))
}

/// The message for a platform that has no such path: `RunError::unsupported`'s wording,
/// as the platform convention asks for (04 section 6).
pub fn no_stdout_msg() -> String {
    "touch - (stdout) is not supported on this platform".to_string()
}
