use gvnix_applet_api::prelude::*;
use gvnix_compress::gzip::{self, Program};

/// The options are the family's (spec card §2).
pub use gzip::GzipArgs as GunzipArgs;

/// `gunzip` as the shared program knows it.
pub const PROGRAM: Program = Program {
    name: "gunzip",
    decompress: true,
    to_stdout: false,
    help: HELP,
    version: version_text,
    actions: crate::actions::NAMES,
};

/// The text of gzip 1.12's `gunzip` script.
const HELP: &str = "\
Usage: gunzip [OPTION]... [FILE]...
Uncompress FILEs (by default, in-place).

Mandatory arguments to long options are mandatory for short options too.

  -c, --stdout      write on standard output, keep original files unchanged
  -f, --force       force overwrite of output file and compress links
  -k, --keep        keep (don't delete) input files
  -l, --list        list compressed file contents
  -n, --no-name     do not save or restore the original name and timestamp
  -N, --name        save or restore the original name and timestamp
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
    gvnix_applet_api::version_text(&<crate::Gunzip as AppletImpl>::META)
}

pub fn command() -> clap::Command {
    gzip::command(&PROGRAM).infer_long_args(true)
}

/// clap's matches do not keep the order of the options; `gzip::parse` reads them as typed.
pub fn parse(_: &clap::ArgMatches, c: &ParseCtx) -> Result<GunzipArgs, UsageError> {
    gzip::parse(&PROGRAM, c)
}
