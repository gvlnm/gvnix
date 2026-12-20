use std::path::PathBuf;

/// macOS and the other Unices have `/dev/stdout` as Linux does (upstream answers the
/// same path: `src/uu/touch/src/platform/unix.rs`).
pub fn stdout_path() -> Option<PathBuf> {
    Some(PathBuf::from("/dev/stdout"))
}

/// Not used here: the path exists.
pub fn no_stdout_msg() -> String {
    "touch - (stdout) is not supported on this platform".to_string()
}
