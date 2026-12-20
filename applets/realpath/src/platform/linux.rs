//! `errno` numbers the resolver has to set itself, and byte strings back to `OsString`
//! (paths are handled as bytes here, as GNU handles them).

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;

/// `ENOENT` (`asm-generic/errno-base.h`): what GNU's `canonicalize.c:196-200` sets for an
/// empty operand, before any system call.
pub const ENOENT: i32 = 2;

/// `ENOTDIR` (`asm-generic/errno-base.h`): what GNU's `realpath.c:249` passes to `error()`
/// when `--relative-to`/`--relative-base` names something that is not a directory.
pub const ENOTDIR: i32 = 20;

/// `ELOOP` (`asm-generic/errno.h`): what GNU's `canonicalize.c:362` sets for a symlink
/// cycle.
pub const ELOOP: i32 = 40;

/// `EINVAL` (`asm-generic/errno-base.h`): what `readlink` sets for a file that is not a
/// symbolic link, which `canonicalize.c:421` reads as "this component is fine".
pub const EINVAL: i32 = 22;

/// `b` as an `OsString`, unchanged.
pub fn os_from_bytes(b: &[u8]) -> OsString {
    OsString::from_vec(b.to_vec())
}
