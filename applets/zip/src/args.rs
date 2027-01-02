use gvnix_applet_api::prelude::*;
use gvnix_archive::zip;

/// The options are in the shared program (spec card §2).
pub use zip::ZipArgs;

pub fn command() -> clap::Command {
    zip::zip_command(<crate::Zip as AppletImpl>::META.version).infer_long_args(true)
}

/// Info-ZIP does not read options as `getopt` does, so the words are read as typed.
pub fn parse(_: &clap::ArgMatches, c: &ParseCtx) -> Result<ZipArgs, UsageError> {
    zip::parse_zip(c)
}
