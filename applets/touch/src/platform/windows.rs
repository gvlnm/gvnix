use std::path::PathBuf;

/// Windows has no path for standard output: the reference's `futimens
/// (STDOUT_FILENO)` (`touch.c:128`) has no equivalent here, and upstream reads the
/// handle through `GetFinalPathNameByHandleW`, which the core does not model. So `-`
/// is refused, and spec card section 6's `-h` on Windows note is carried by the core's
/// own `set_times`, which reports `Unsupported` off Unix (NOTES.md).
pub fn stdout_path() -> Option<PathBuf> {
    None
}

/// Upstream's wording for the same case (`src/uu/touch/src/touch.rs`,
/// `test_touch_dash_unsupported` expects it for WASI).
pub fn no_stdout_msg() -> String {
    "touch - (stdout) is not supported on this platform".to_string()
}
