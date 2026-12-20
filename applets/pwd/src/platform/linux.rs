//! The Linux half of spec card §6. Linux keeps no logical working directory: the
//! kernel's `getcwd(3)` reconstructs the physical name from the inode chain, and the
//! shell's `$PWD` is the only logical name there is. Those are upstream's own reasons
//! (`vendor/uutils-coreutils/src/uu/pwd/src/pwd.rs:21-115`); its `#[cfg]`s live here,
//! because 04 §6 keeps platform `#[cfg]` in this directory.

use gvnix_applet_api::prelude::*;

/// `-P` — upstream's `#[cfg(unix)]` branch of `physical_path` (`pwd.rs:21-31`): the
/// stage's directory is already the physical name, so there is nothing to resolve and
/// no second syscall.
pub fn physical_cwd(ctx: &RunCtx) -> PathBuf {
    ctx.cwd().to_path_buf()
}

/// `-L` — upstream's `#[cfg(not(windows))]` path (`pwd.rs:48-115`): `$PWD` is a
/// candidate name for this directory, so `upstream::paths::logical_path` checks it
/// against the current directory before printing it.
pub fn logical_checks_pwd() -> bool {
    true
}

/// `\\?\` is a Windows spelling of a path (upstream's `#[cfg(windows)]` strip,
/// `pwd.rs:124-131`); a Linux path is printed exactly as it stands.
pub fn strip_device_prefix(p: PathBuf) -> PathBuf {
    p
}
