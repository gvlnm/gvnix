//! Windows, spec card §6: `getcwd()` on Windows seems to include symlinks (upstream's
//! note, `pwd.rs:41`), so the stage's own directory already is the logical name and
//! `$PWD` is never consulted; the physical name, in contrast, has to be resolved.
//! Upstream's `#[cfg(windows)]`/`#[cfg(not(unix))]` branches live here (04 §6). NOTES.md
//! records what the drive-letter form prints.

use gvnix_applet_api::prelude::*;

/// `-P` — upstream's `#[cfg(not(unix))]` branch of `physical_path` (`pwd.rs:33-37`,
/// `path.canonicalize()`): Windows' current directory is not necessarily link-free, so
/// resolve it. The resolution goes through the stage's `AuthFs`, because 04 §5 expects
/// every path an applet touches to be authorized and 04 §7 forbids `std::fs` here; a
/// name that will not resolve is printed as it stands, which is what our Unix-branch
/// caller does with an unresolvable `$PWD` too (upstream's `physical_path` errors
/// instead — see UPSTREAM.md, "Upstream differences found", 4).
pub fn physical_cwd(ctx: &RunCtx) -> PathBuf {
    ctx.fs()
        .canonicalize(ctx.cwd(), CanonMode::Existing)
        .unwrap_or_else(|_| ctx.cwd().to_path_buf())
}

/// `-L` — upstream's `#[cfg(windows)]` early return (`pwd.rs:42-46`): there is no
/// separate logical name to check, so `upstream::paths::logical_path` prints the stage's
/// directory itself and never looks at `$PWD`.
pub fn logical_checks_pwd() -> bool {
    false
}

/// Upstream's `#[cfg(windows)]` block, `pwd.rs:124-131`: `\\?\` is a prefix Windows
/// gives to paths under certain circumstances, including when canonicalizing them; with
/// the right extension trait we could remove it losslessly, but we print lossily anyway.
pub fn strip_device_prefix(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy(); // lint: allow(lossy) Windows device prefix
    match s.strip_prefix(r"\\?\") {
        Some(stripped) => PathBuf::from(stripped),
        None => p,
    }
}
