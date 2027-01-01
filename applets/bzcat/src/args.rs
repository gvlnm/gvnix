use gvnix_applet_api::prelude::*;
use gvnix_compress::bzip2::{self, Program};

/// The options are the family's (spec card §2).
pub use bzip2::Bzip2Args as BzcatArgs;

/// `bzcat` as the shared program knows it.
pub const PROGRAM: Program = Program {
    name: "bzcat",
    decompress: true,
    to_stdout: true,
    help: "",
    version: version_text,
    actions: crate::actions::NAMES,
};

/// The core's text (08 §2): the reference's version; ours is `--gvnix-version`.
fn version_text() -> String {
    gvnix_applet_api::version_text(&<crate::Bzcat as AppletImpl>::META)
}

pub fn command() -> clap::Command {
    bzip2::command(&PROGRAM).infer_long_args(true)
}

/// clap's matches do not keep the order of the options; `bzip2::parse` reads them as typed.
pub fn parse(_: &clap::ArgMatches, c: &ParseCtx) -> Result<BzcatArgs, UsageError> {
    bzip2::parse(&PROGRAM, c)
}
