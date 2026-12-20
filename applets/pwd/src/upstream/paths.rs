// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.
//
// gvnix: copied from vendor/uutils-coreutils (MIT), with only the I/O adapted
// (08 §1.1): `std::env::current_dir` is `RunCtx::cwd`, `std::env::var_os("PWD")` is
// `RunCtx::env`, `std::fs::metadata` is `RunCtx::fs` (so the policy applies, 04 §5).
// The approach per function is recorded in `applets/pwd/UPSTREAM.md`.

// used by `looks_reasonable` on every platform; whether `-L` consults `$PWD` at all is
// `platform::logical_checks_pwd`, the same question upstream asks with `#[cfg(windows)]`
// (04 §6 keeps that `#[cfg]` in `src/platform/`).
use std::path::Path;

use gvnix_applet_api::prelude::*;

// upstream: src/uu/pwd/src/pwd.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`physical_path`, lines 21-37).

/// `-P`: the directory with every symbolic link resolved. On Unix the stage's
/// working directory is already that — `getcwd(3)` reconstructs it from the inode
/// chain (pubs.opengroup.org/onlinepubs/9699919799/functions/getcwd.html, as
/// upstream notes) — so there is nothing to resolve; on Windows there is.
///
/// That choice is upstream's `#[cfg(unix)]`/`#[cfg(not(unix))]` pair of branches
/// (`pwd.rs:21-37`), and it lives in `src/platform/`, because 04 §6 keeps platform
/// `#[cfg]` there. upstream's `physical_path` is `env::current_dir()` (a thin wrapper
/// around `libc::getcwd`), infallible to reach on Unix; here the core has already
/// resolved the stage's directory, so it is infallible here too.
pub fn physical_path(ctx: &RunCtx) -> PathBuf {
    crate::platform::physical_cwd(ctx)
}

// upstream: src/uu/pwd/src/pwd.rs (`logical_path`, lines 40-115), the whole
// `#[cfg(not(windows))]` body with `looks_reasonable` inside it.

/// `-L`: `$PWD` when it names the current directory, else the physical name.
///
/// If we're not on Windows we do things Unix-style. Typical Unix-like kernels don't
/// keep track of the logical working directory — `getcwd()` reconstructs a path from
/// the precise directory the process is in — so the logical name is the shell's
/// `$PWD`, and we check carefully if that variable looks reasonable, falling back to
/// the physical path if not. (upstream's comment, lines 49-62; POSIX:
/// pubs.opengroup.org/onlinepubs/9699919799/utilities/pwd.html.)
pub fn logical_path(ctx: &RunCtx, pwd: Option<&OsStr>) -> PathBuf {
    // getcwd() on Windows seems to include symlinks, so the stage's own directory
    // already is the logical name (upstream's `#[cfg(windows)]` branch, answered by
    // `platform::logical_checks_pwd`); every other system does the check below.
    if !crate::platform::logical_checks_pwd() {
        return ctx.cwd().to_path_buf();
    }

    fn looks_reasonable(ctx: &RunCtx, path: &Path) -> bool {
        // First, check if it's an absolute path. (upstream: pwd.rs:66-68)
        if !path.has_root() {
            return false;
        }

        // Then, make sure there are no . or .. components. Path::components() isn't
        // useful here, it normalizes those out. Use as_encoded_bytes since . and ..
        // are valid unicode. (upstream: pwd.rs:70-79)
        if path
            .as_os_str()
            .as_encoded_bytes()
            .split(|&b| std::path::is_separator(b as char))
            .any(|p| p == b"." || p == b"..")
        {
            return false;
        }

        // Finally, check if it matches the directory we're in. (upstream: pwd.rs:81-95,
        // `metadata(path)`/`metadata(".")` and the `dev`/`ino` compare.) GNU 9.4 does the
        // same and reaches for `getcwd` only after the pair mismatches or one of the
        // stats fails — strace in the reference image, 2026-12-02 — and `identity()` is
        // `(st_dev, st_ino)` (04 §5). The follow flag is `true`: GNU stats the thing
        // named, links resolved; a failing stat is a mismatch.
        let fs = ctx.fs();
        match (fs.metadata(path, true), fs.metadata(Path::new("."), true)) {
            (Ok(a), Ok(b)) => {
                matches!((a.identity(), b.identity()), (Some(x), Some(y)) if x == y)
            }
            _ => false,
        }
    }

    match pwd.map(Path::new) {
        Some(value) if looks_reasonable(ctx, value) => value.to_path_buf(),
        // no `$PWD`, or one that does not name this directory: as `-P`
        // (pitfall 2 — silently).
        _ => physical_path(ctx),
    }
}
