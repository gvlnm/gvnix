//! Any other system (the `else` of `platform/mod.rs`'s `cfg_if`): upstream treats it as
//! "not Unix" for `-P" — "on other systems we also resolve it, just in case" (`pwd.rs:33`)
//! — and as "not Windows" for `-L`, so `$PWD` is a candidate name.

use gvnix_applet_api::prelude::*;

/// `-P` — upstream's `#[cfg(not(unix))]` branch: resolve, and print the stage's
/// directory itself if that fails.
pub fn physical_cwd(ctx: &RunCtx) -> PathBuf {
    ctx.fs()
        .canonicalize(ctx.cwd(), CanonMode::Existing)
        .unwrap_or_else(|_| ctx.cwd().to_path_buf())
}

/// `-L` — upstream's `#[cfg(not(windows))]` path: `$PWD` is checked.
pub fn logical_checks_pwd() -> bool {
    true
}

/// Not a Windows path: nothing to strip.
pub fn strip_device_prefix(p: PathBuf) -> PathBuf {
    p
}
