use gvnix_applet_api::getopt::OptTable;
use gvnix_applet_api::prelude::*;
use gvnix_archive::tar;

/// The options are in the shared program (spec card §2).
pub use tar::TarArgs;

pub fn command() -> clap::Command {
    tar::command("tar", <crate::Tar as AppletImpl>::META.version).infer_long_args(true)
}

/// clap's matches do not keep the order of the options; `tar::parse` reads them as typed.
pub fn parse(_: &clap::ArgMatches, c: &ParseCtx) -> Result<TarArgs, UsageError> {
    tar::parse(&OptTable::new(&command()), c)
}
