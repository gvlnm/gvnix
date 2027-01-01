//! `gzip`, `gunzip` and `zcat`, as GNU gzip 1.12.
//!
//! An applet declares a [`Program`] and passes its calls on: [`command`], [`parse`],
//! [`actions`], [`describe`], [`run`], [`formatter`], [`usage_hint`].

mod args;
mod codec;
mod list;
mod names;
mod run;

pub use crate::program::Program;
pub use args::{GZIP_HELP, GzipArgs, Show, command, parse, usage_hint};
pub use codec::{
    DecodeOpts, Decoded, EncodeOpts, Encoded, End, Fail, Method, Unpack, decode, encode,
};
pub use list::{PACKED, describe, formatter};
pub use names::{packed, stored, suffix_at, unpacked};
pub use run::run;

use crate::program::Plan;
use gvnix_applet_api::prelude::*;

/// The name in every message, whichever of the three was called: `gunzip` and `zcat` are
/// scripts that start `gzip`.
pub const PROG: &str = "gzip";

/// The actions of an invocation (the cards' §5).
pub fn actions(p: &Program, a: &GzipArgs) -> Vec<Action> {
    let made = |o: &OsString| match (a.recursive, a.decompress) {
        // the files of a tree are checked one by one, when they are made
        (true, _) => o.clone(),
        (_, false) => packed(Path::new(o), &a.suffix).into(),
        (_, true) => {
            unpacked(Path::new(o), &a.suffix).map_or_else(|| o.clone(), PathBuf::into_os_string)
        }
    };
    Plan {
        operands: &a.operands,
        recursive: a.recursive,
        in_place: !a.to_stdout,
        keep: a.keep,
        force: a.force > 0,
    }
    .actions(p, made)
}
