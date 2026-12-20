//! The other Unixes (macOS, BSD): the same as Linux. `getcwd(3)` is specified to return
//! the physical path on any POSIX system (pubs.opengroup.org/onlinepubs/9699919799/
//! functions/getcwd.html, the reference upstream cites), and none of them keeps a
//! logical working directory for `pwd` to read. Upstream's `#[cfg(unix)]`/
//! `#[cfg(not(windows))]` branches therefore apply here unchanged (04 §6 puts the
//! `#[cfg]` in this file).

use gvnix_applet_api::prelude::*;

/// `-P` — upstream's `#[cfg(unix)]` branch of `physical_path`: the stage's directory,
/// which `getcwd(3)` already resolved.
pub fn physical_cwd(ctx: &RunCtx) -> PathBuf {
    ctx.cwd().to_path_buf()
}

/// `-L` — upstream's `#[cfg(not(windows))]` path: `$PWD` names a candidate that
/// `upstream::paths::logical_path` checks.
pub fn logical_checks_pwd() -> bool {
    true
}

/// Not a Windows path: nothing to strip (upstream's `#[cfg(windows)]` block).
pub fn strip_device_prefix(p: PathBuf) -> PathBuf {
    p
}
