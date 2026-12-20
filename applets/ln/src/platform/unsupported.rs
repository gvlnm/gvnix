//! The same names and numbers as `linux.rs`, for a platform with no GNU to match (G1 only
//! asks that it compiles).

use gvnix_applet_api::AuthFs;
use gvnix_applet_api::prelude::*;
use std::ffi::OsStr;

/// `ENOENT` (`errno.h`).
pub const ENOENT: i32 = 2;
/// `ENOTDIR` (`errno.h`).
pub const ENOTDIR: i32 = 20;
/// `EINVAL` (`errno.h`).
pub const EINVAL: i32 = 22;
/// `ENAMETOOLONG` (`errno.h`).
pub const ENAMETOOLONG: i32 = 36;
/// `EMLINK` (`errno.h`).
pub const EMLINK: i32 = 31;
/// `EDQUOT` (`errno.h`).
pub const EDQUOT: i32 = 122;
/// `ENOSPC` (`errno.h`).
pub const ENOSPC: i32 = 28;
/// `EROFS` (`errno.h`).
pub const EROFS: i32 = 30;

/// `ELOOP` (`errno.h`).
pub const ELOOP: i32 = 40;

/// `PATH_MAX`.
pub const PATH_MAX: usize = 4096;

/// `b` as an `OsString`, through UTF-8 (see the same note in `windows.rs`).
pub fn os_from_bytes(b: &[u8]) -> OsString {
    OsString::from(String::from_utf8_lossy(b).into_owned()) // lint: allow(lossy) no byte API here
}

/// The kind for `AuthFs::symlink`; this platform has neither symbolic links nor a GNU to
/// compare with.
pub fn symlink_kind(_fs: &AuthFs, _src: &OsStr) -> LinkKind {
    LinkKind::File
}
