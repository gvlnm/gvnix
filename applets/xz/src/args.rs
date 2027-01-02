use gvnix_applet_api::prelude::*;
use gvnix_compress::xz::{self, Program};

/// The options are the family's (spec card §2).
pub use xz::XzArgs;

/// `xz` as the shared program knows it.
pub const PROGRAM: Program = Program {
    name: "xz",
    decompress: false,
    to_stdout: false,
    help: "",
    version: version_text,
    actions: crate::actions::NAMES,
};

/// The core's text (08 §2): the reference's version; ours is `--gvnix-version`.
fn version_text() -> String {
    gvnix_applet_api::version_text(&<crate::Xz as AppletImpl>::META)
}

pub fn command() -> clap::Command {
    xz::command(&PROGRAM).infer_long_args(true)
}

/// clap's matches do not keep the order of the options; `xz::parse` reads them as typed.
pub fn parse(_: &clap::ArgMatches, c: &ParseCtx) -> Result<XzArgs, UsageError> {
    xz::parse(&PROGRAM, c)
}
