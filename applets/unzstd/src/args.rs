use gvnix_applet_api::prelude::*;
use gvnix_compress::zstd::{self, Program};

/// The options are the family's (spec card §2).
pub use zstd::ZstdArgs as UnzstdArgs;

/// `unzstd` as the shared program knows it.
pub const PROGRAM: Program = Program {
    name: "unzstd",
    decompress: true,
    to_stdout: false,
    help: "",
    version: version_text,
    actions: crate::actions::NAMES,
};

/// The core's text (08 §2): the reference's version; ours is `--gvnix-version`.
fn version_text() -> String {
    gvnix_applet_api::version_text(&<crate::Unzstd as AppletImpl>::META)
}

pub fn command() -> clap::Command {
    zstd::command(&PROGRAM).infer_long_args(true)
}

/// clap's matches do not keep the order of the options; `zstd::parse` reads them as typed.
pub fn parse(_: &clap::ArgMatches, c: &ParseCtx) -> Result<UnzstdArgs, UsageError> {
    zstd::parse(&PROGRAM, c)
}
