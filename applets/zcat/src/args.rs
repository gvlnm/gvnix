use gvnix_applet_api::prelude::*;
use gvnix_compress::gzip::{self, Program};

/// The options are the family's (spec card §2).
pub use gzip::GzipArgs as ZcatArgs;

/// `zcat` as the shared program knows it.
pub const PROGRAM: Program = Program {
    name: "zcat",
    decompress: true,
    to_stdout: true,
    help: HELP,
    version: version_text,
    actions: crate::actions::NAMES,
};

/// The text of gzip 1.12's `zcat` script.
const HELP: &str = "\
Usage: zcat [OPTION]... [FILE]...
Uncompress FILEs to standard output.

  -f, --force       force; read compressed data even from a terminal
  -l, --list        list compressed file contents
  -q, --quiet       suppress all warnings
  -r, --recursive   operate recursively on directories
  -S, --suffix=SUF  use suffix SUF on compressed files
      --synchronous synchronous output (safer if system crashes, but slower)
  -t, --test        test compressed file integrity
  -v, --verbose     verbose mode
      --help        display this help and exit
      --version     display version information and exit

With no FILE, or when FILE is -, read standard input.

Report bugs to <bug-gzip@gnu.org>.
";

/// The core's text (08 §2): the reference's version; ours is `--gvnix-version`.
fn version_text() -> String {
    gvnix_applet_api::version_text(&<crate::Zcat as AppletImpl>::META)
}

pub fn command() -> clap::Command {
    gzip::command(&PROGRAM).infer_long_args(true)
}

/// clap's matches do not keep the order of the options; `gzip::parse` reads them as typed.
pub fn parse(_: &clap::ArgMatches, c: &ParseCtx) -> Result<ZcatArgs, UsageError> {
    gzip::parse(&PROGRAM, c)
}
