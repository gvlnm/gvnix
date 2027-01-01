//! `gzip`, `gunzip` and `zcat`, as GNU gzip 1.12.
//!
//! An applet declares a [`Program`] and passes its calls on: [`command`], [`parse`],
//! [`actions`], [`describe`], [`run`], [`formatter`], [`usage_hint`].

mod args;
mod codec;
mod list;
mod names;
mod run;

pub use args::{GZIP_HELP, GzipArgs, Show, command, parse, usage_hint};
pub use codec::{
    DecodeOpts, Decoded, EncodeOpts, Encoded, End, Fail, Method, Unpack, decode, encode,
};
pub use list::{PACKED, describe, formatter};
pub use names::{packed, stored, suffix_at, unpacked};
pub use run::run;

use gvnix_applet_api::prelude::*;

/// The name in every message, whichever of the three was called: `gunzip` and `zcat` are
/// scripts that start `gzip`.
pub const PROG: &str = "gzip";

/// One of the three.
#[derive(Clone, Copy, Debug)]
pub struct Program {
    pub name: &'static str,
    /// `-d` is given (`gunzip`, `zcat`).
    pub decompress: bool,
    /// `-c` is given (`zcat`).
    pub to_stdout: bool,
    /// The text of `NAME --help`, when that is the first argument; `gzip`'s otherwise.
    pub help: &'static str,
    /// The `--version` text.
    pub version: fn() -> String,
    /// The names of its actions: read, write, remove the source, replace a file.
    pub actions: [&'static str; 4],
}

/// The actions of an invocation (the cards' §5).
pub fn actions(p: &Program, a: &GzipArgs) -> Vec<Action> {
    let [read, write, remove, overwrite] = p.actions;
    let mut r = Action::new(read).paths(&a.operands);
    if a.recursive {
        r = r.attr("recursive", true);
    }
    let mut v = vec![r];
    if a.to_stdout {
        return v;
    }
    let sources: Vec<OsString> = a.operands.iter().filter(|o| *o != "-").cloned().collect();
    if sources.is_empty() {
        return v;
    }
    let made: Vec<OsString> = sources
        .iter()
        .map(|o| match (a.recursive, a.decompress) {
            // the files of a tree are checked one by one, when they are made
            (true, _) => o.clone(),
            (_, false) => packed(Path::new(o), &a.suffix).into(),
            (_, true) => {
                unpacked(Path::new(o), &a.suffix).map_or_else(|| o.clone(), PathBuf::into_os_string)
            }
        })
        .collect();
    v.push(Action::new(write).paths(&made));
    if !a.keep {
        v.push(Action::new(remove).paths(&sources));
    }
    if a.force > 0 {
        v.push(Action::new(overwrite).paths(&made));
    }
    v
}
