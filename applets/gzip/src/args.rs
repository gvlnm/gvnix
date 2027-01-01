use gvnix_applet_api::prelude::*;
use gvnix_compress::gzip::{self, Program};

/// The options are the family's (spec card §2).
pub use gzip::GzipArgs;

/// `gzip` as the shared program knows it.
pub const PROGRAM: Program = Program {
    name: "gzip",
    decompress: false,
    to_stdout: false,
    help: gvnix_compress::gzip::GZIP_HELP,
    version: version_text,
    actions: crate::actions::NAMES,
};

/// The core's text (08 §2): the reference's version; ours is `--gvnix-version`.
fn version_text() -> String {
    gvnix_applet_api::version_text(&<crate::Gzip as AppletImpl>::META)
}

pub fn command() -> clap::Command {
    gzip::command(&PROGRAM).infer_long_args(true)
}

/// clap's matches do not keep the order of the options; `gzip::parse` reads them as typed.
pub fn parse(_: &clap::ArgMatches, c: &ParseCtx) -> Result<GzipArgs, UsageError> {
    gzip::parse(&PROGRAM, c)
}
