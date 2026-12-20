//! The `errno` numbers `ln` has to match or set itself, `PATH_MAX`, byte strings back to
//! `OsString` (a file name is bytes here, as GNU handles it), and the link kind.

use gvnix_applet_api::AuthFs;
use gvnix_applet_api::prelude::*;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStringExt;

/// `ENOENT` (`asm-generic/errno-base.h`): what the system calls report for an empty
/// operand (`ln.c:562-563`'s `""` operands) and for a name that is not there.
pub const ENOENT: i32 = 2;

/// `ENOTDIR` (`asm-generic/errno-base.h`): what `ln.c:619-620` sets when the operand taken as a
/// target directory is not one, and what the `openat` of `ln.c:613` reports for it.
pub const ENOTDIR: i32 = 20;

/// `EINVAL` (`asm-generic/errno-base.h`): one of the three errnos for which `ln.c:607`
/// still goes on to treat the last operand as a directory.
pub const EINVAL: i32 = 22;

/// `ENAMETOOLONG` (`asm-generic/errno.h`): `src/relpath.c:130` reports it when a relative
/// target does not fit the `PATH_MAX` buffer, and `ln.c:374` asks for a different message
/// for it.
pub const ENAMETOOLONG: i32 = 36;

/// `EMLINK` (`asm-generic/errno.h`): `ln.c:377-378` names only the source for it.
pub const EMLINK: i32 = 31;

/// `EDQUOT` (`asm-generic/errno.h`): grouped with `EEXIST`/`ENOSPC`/`EROFS` by
/// `ln.c:379-381`.
pub const EDQUOT: i32 = 122;

/// `ENOSPC` (`asm-generic/errno-base.h`).
pub const ENOSPC: i32 = 28;

/// `EROFS` (`asm-generic/errno-base.h`).
pub const EROFS: i32 = 30;

/// `ELOOP` (`asm-generic/errno.h`): what a name whose resolution never ends answers
/// (`self` a link to `self/self`). `run.rs` asks the kernel that question before walking
/// such a name: `linkat`'s `AT_SYMLINK_FOLLOW` and `stat` stop at `MAXSYMLINKS` (40)
/// traversals, where GNU's own walk (`lib/canonicalize.c:344-362`) does not.
pub const ELOOP: i32 = 40;

/// `PATH_MAX` (`linux/limits.h`): the buffer `ln.c:137` writes the relative target into.
pub const PATH_MAX: usize = 4096;

/// `b` as an `OsString`, unchanged.
pub fn os_from_bytes(b: &[u8]) -> OsString {
    OsString::from_vec(b.to_vec())
}

/// The kind for `AuthFs::symlink`. On Linux `symlink(2)` has no file/dir distinction, so
/// the kind is not read (spec card §6): choosing it costs a `stat` for nothing.
pub fn symlink_kind(_fs: &AuthFs, _src: &OsStr) -> LinkKind {
    LinkKind::File
}
