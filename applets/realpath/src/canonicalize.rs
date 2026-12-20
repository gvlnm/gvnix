//! GNU's `canonicalize_mode_t` (`lib/canonicalize.h:33-46`), the word `realpath`'s option
//! loop builds (realpath.c:175-213), and the call that hands it to the core.
//!
//! The resolver itself is the core's since 0.1.1 (api-0.47, `AuthFs::canonicalize_links`):
//! it is the port of gnulib `canonicalize_filename_mode_stk` this applet carried in 0.1.0,
//! moved into `gvnix-sys` after the review so `readlink` and the core share it.

use crate::platform;
use gvnix_applet_api::AuthFs;
use gvnix_applet_api::prelude::*;
use std::io;
use std::path::Path;

/// `CAN_EXISTING`: all components must exist (canonicalize.h:36).
pub const CAN_EXISTING: u32 = 0;

/// `CAN_ALL_BUT_LAST`: all but the last — `realpath`'s default (canonicalize.h:39, used as
/// the starting `can_mode` at realpath.c:175).
pub const CAN_ALL_BUT_LAST: u32 = 1;

/// `CAN_MISSING`: no component need exist (canonicalize.h:42, set by `-m` at
/// realpath.c:198-201).
pub const CAN_MISSING: u32 = 2;

/// `CAN_NOLINKS`: do not expand symbolic links — set by `-s` and by the first pass of `-L`
/// (canonicalize.h:45, realpath.c:202-209).
pub const CAN_NOLINKS: u32 = 4;

/// `CAN_MODE_MASK`: the two bits the three existence modes occupy (canonicalize.c:183).
pub const CAN_MODE_MASK: u32 = 3;

/// `canonicalize_filename_mode (name, can_mode)` (canonicalize.c:457-469), relative to the
/// stage's working directory (`ctx.fs()` resolves against `ctx.cwd()`; spec card §7.1).
pub fn canonicalize(
    fs: &AuthFs,
    _cwd: &Path,
    name: &[u8],
    can_mode: u32,
) -> Result<Vec<u8>, io::Error> {
    let mode = match can_mode & CAN_MODE_MASK {
        CAN_EXISTING => CanonMode::Existing,
        CAN_MISSING => CanonMode::Missing,
        _ => CanonMode::AllButLast,
    };
    let links = if can_mode & CAN_NOLINKS != 0 {
        CanonLinks::Keep
    } else {
        CanonLinks::Follow
    };
    let name = platform::os_from_bytes(name);
    let out = fs.canonicalize_links(Path::new(&name), mode, links)?;
    Ok(out.as_os_str().as_encoded_bytes().to_vec())
}
