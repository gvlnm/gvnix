use gvnix_applet_api::checksum::{self, Algo, Family, Program};
use gvnix_applet_api::prelude::*;

// api-0.110: the option loop, the checks after it and the clap command are the core's
// `gvnix_applet_api::checksum` (moved there from this file, with its tests, so that every
// program of GNU's checksum family shares them). What is `md5sum`'s own is below: its
// `Program` (name, algorithm, GNU's `--help` text, gvnix's `--version`).
//
// In-scope flags (spec card §2) — every GNU option this command has, so spec card §3 is
// empty and nothing here answers `UsageError::unsupported`:
//
//   FILE…                     the operands; none, or `-`, is the stage input
//   -b, --binary              the mode marker only (GNU computes the same digest either way)
//   -t, --text                the same, the other marker
//   -c, --check               read checksums from the FILEs and check them
//   --tag                     create a BSD-style checksum
//   -z, --zero                NUL line ends, no file name escaping
//   --ignore-missing          check mode: don't fail or report status for missing files
//   --quiet                   check mode: don't print OK for each verified file
//   --status                  check mode: no output, the status code says it
//   --strict                  check mode: exit non-zero for improperly formatted lines
//   -w, --warn                check mode: warn about each improperly formatted line

/// What `-c` reports (the core's `CheckReport`), for the tests of the plan and schema.
#[cfg(test)]
pub use checksum::CheckReport as Report;
/// This applet's arguments are the family's.
pub use checksum::ChecksumArgs as Md5sumArgs;
pub use checksum::Mode;

/// `md5sum` as the checksum module knows it.
pub const PROGRAM: Program = Program {
    name: "md5sum",
    family: Family::Fixed(Algo::Md5),
    usage: "Usage: md5sum [OPTION]... [FILE]...",
    about: "Print or check MD5 (128-bit) checksums.",
    help: help_text,
    version: version_text,
};

pub fn command() -> clap::Command {
    // The core's builder already infers long arguments; naming it here is what 04 §8 asks an
    // applet's `command()` to show, and `cargo xtask lint` looks for it in this crate.
    checksum::command(&PROGRAM).infer_long_args(true)
}

pub fn parse(m: &clap::ArgMatches, c: &ParseCtx) -> Result<Md5sumArgs, UsageError> {
    checksum::parse(&PROGRAM, m, c)
}

/// The text of `md5sum --help` (stdout, exit 0): GNU 9.4's own, so the two agree byte
/// for byte. The golden case `md5sum-help` is recorded from the reference.
pub fn help_text() -> String {
    r#"Usage: md5sum [OPTION]... [FILE]...
Print or check MD5 (128-bit) checksums.

With no FILE, or when FILE is -, read standard input.
  -b, --binary          read in binary mode
  -c, --check           read checksums from the FILEs and check them
      --tag             create a BSD-style checksum
  -t, --text            read in text mode (default)
  -z, --zero            end each output line with NUL, not newline,
                          and disable file name escaping

The following five options are useful only when verifying checksums:
      --ignore-missing  don't fail or report status for missing files
      --quiet           don't print OK for each successfully verified file
      --status          don't output anything, status code shows success
      --strict          exit non-zero for improperly formatted checksum lines
  -w, --warn            warn about improperly formatted checksum lines

      --help        display this help and exit
      --version     output version information and exit

The sums are computed as described in RFC 1321.
When checking, the input should be a former output of this program.
The default mode is to print a line with: checksum, a space,
a character indicating input mode ('*' for binary, ' ' for text
or where binary is insignificant), and name for each FILE.

Note: There is no difference between binary mode and text mode on GNU systems.

GNU coreutils online help: <https://www.gnu.org/software/coreutils/>
Report any translation bugs to <https://translationproject.org/team/>
Full documentation <https://www.gnu.org/software/coreutils/md5sum>
or available locally via: info '(coreutils) md5sum invocation'
"#
    .to_string()
}

/// The text of `md5sum --version` (stdout, exit 0). GNU names its package; gvnix names
/// itself, as `date`, `uname` and `sleep` do (NOTES.md, "Deliberate deviations").
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Md5sum as gvnix_applet_api::AppletImpl>::META)
}

#[cfg(test)]
pub(crate) fn matches_for(args: &[&str]) -> ArgMatches {
    let cmd = command();
    let argv: Vec<OsString> = std::iter::once("md5sum")
        .chain(args.iter().copied())
        .map(OsString::from)
        .collect();
    cmd.try_get_matches_from(argv)
        .unwrap_or_else(|e| panic!("clap must accept {args:?}: {e}"))
}

#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "md5sum".into(),
        args: args.iter().map(OsString::from).collect(),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The parse itself is the core's and is tested there (`checksum::args`, the tests that
    /// were here); this applet's own part is its text.
    #[test]
    fn help_lists_every_in_scope_option() {
        let h = help_text();
        for o in [
            "-b, --binary",
            "-c, --check",
            "--tag",
            "-t, --text",
            "-z, --zero",
            "--ignore-missing",
            "--quiet",
            "--status",
            "--strict",
            "-w, --warn",
        ] {
            assert!(h.contains(o), "missing {o}");
        }
        assert!(h.ends_with("md5sum invocation'\n"));
        assert!(version_text().starts_with("md5sum (gvnix, GNU coreutils compatible) 9.4\n"));
    }

    /// The command is the family's for this program: GNU's options in GNU's order.
    #[test]
    fn command_is_the_familys() {
        command().debug_assert();
        let a = parse(&matches_for(&["--tag", "f"]), &ctx_for(&["--tag", "f"])).expect("parse");
        assert_eq!(a.algo(), Some(Algo::Md5));
        assert_eq!(
            a.mode(),
            Some(Mode::Compute {
                tagged: true,
                binary: true,
                zero: false
            })
        );
    }
}
