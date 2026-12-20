use std::path::PathBuf;

/// Any other platform: no path for standard output.
pub fn stdout_path() -> Option<PathBuf> {
    None
}

pub fn no_stdout_msg() -> String {
    "touch - (stdout) is not supported on this platform".to_string()
}
