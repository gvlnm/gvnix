//! The same names as `linux.rs`, for macOS/BSD (G1 asks these only to compile; the gates
//! run on Linux). The numbers are from macOS `<sys/errno.h>` and are used only to build an error whose text then comes from the platform's
//! `strerror`, so a wrong one would change a message, never a decision: the decisions here
//! are taken on `ErrorKind` (`AlreadyExists`, `NotFound`), which Rust maps for every
//! platform.

use gvnix_applet_api::AuthFs;
use gvnix_applet_api::prelude::*;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStringExt;

/// `ENOENT`.
pub const ENOENT: i32 = 2;
/// `ENOTDIR`.
pub const ENOTDIR: i32 = 20;
/// `EINVAL`.
pub const EINVAL: i32 = 22;
/// `ENAMETOOLONG`.
pub const ENAMETOOLONG: i32 = 63;
/// `EMLINK`.
pub const EMLINK: i32 = 31;
/// `EDQUOT`.
pub const EDQUOT: i32 = 69;
/// `ENOSPC`.
pub const ENOSPC: i32 = 28;
/// `EROFS`.
pub const EROFS: i32 = 30;

/// `ELOOP` (`sys/errno.h` on the non-Linux Unices this file covers).
pub const ELOOP: i32 = 62;

/// `PATH_MAX` (`sys/syslimits.h`).
pub const PATH_MAX: usize = 1024;

/// `b` as an `OsString`, unchanged.
pub fn os_from_bytes(b: &[u8]) -> OsString {
    OsString::from_vec(b.to_vec())
}

/// The kind for `AuthFs::symlink`: these systems' `symlink(2)` has no file/dir
/// distinction either (spec card §6).
pub fn symlink_kind(_fs: &AuthFs, _src: &OsStr) -> LinkKind {
    LinkKind::File
}
