use gvnix_applet_api::prelude::*;
use gvnix_archive::zip;

/// The options are in the shared program (spec card §2).
pub use zip::UnzipArgs;

pub fn command() -> clap::Command {
    zip::unzip_command(<crate::Unzip as AppletImpl>::META.version).infer_long_args(true)
}

/// Info-ZIP does not read options as `getopt` does, so the words are read as typed.
pub fn parse(_: &clap::ArgMatches, c: &ParseCtx) -> Result<UnzipArgs, UsageError> {
    zip::parse_unzip(c)
}
