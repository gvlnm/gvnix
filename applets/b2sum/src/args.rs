use gvnix_applet_api::checksum::{self, Family, Program};
use gvnix_applet_api::prelude::*;

// api-0.110: the option loop, the checks after it and the clap command are the core's
// `gvnix_applet_api::checksum` (written for `sha256sum` and shared by every program of GNU's
// checksum family since, `b2sum` included: it is the `Family::Blake2b` member with `-l`).
// What is `b2sum`'s own is below: its `Program` (name, algorithm family, GNU's `--help`
// text, gvnix's `--version`).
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
//   -l, --length=BITS         digest length in bits: a multiple of 8, at most 512; `0` is 512
//   --ignore-missing          check mode: don't fail or report status for missing files
//   --quiet                   check mode: don't print OK for each verified file
//   --status                  check mode: no output, the status code says it
//   --strict                  check mode: exit non-zero for improperly formatted lines
//   -w, --warn                check mode: warn about each improperly formatted line

/// What `-c` reports (the core's `CheckReport`), for the tests of the plan and schema.
#[cfg(test)]
pub use checksum::CheckReport as Report;
/// This applet's arguments are the family's (with `-l`, which `Family::Blake2b` declares).
pub use checksum::ChecksumArgs as B2sumArgs;
pub use checksum::Mode;

/// `b2sum` as the checksum module knows it.
pub const PROGRAM: Program = Program {
    name: "b2sum",
    family: Family::Blake2b,
    usage: "Usage: b2sum [OPTION]... [FILE]...",
    about: "Print or check BLAKE2b (512-bit) checksums.",
    help: help_text,
    version: version_text,
};

pub fn command() -> clap::Command {
    // `checksum::command` sets this in the core; set it here too, so that the applet's own
    // `command()` shows the 04 §8 rule (`cargo xtask lint-applet` reads this file).
    checksum::command(&PROGRAM).infer_long_args(true)
}

pub fn parse(m: &clap::ArgMatches, c: &ParseCtx) -> Result<B2sumArgs, UsageError> {
    checksum::parse(&PROGRAM, m, c)
}

/// The text of `b2sum --help` (stdout, exit 0): GNU 9.4's own, so the two agree byte
/// for byte. The golden case `b2sum-help` is recorded from the reference.
pub fn help_text() -> String {
    r#"Usage: b2sum [OPTION]... [FILE]...
Print or check BLAKE2b (512-bit) checksums.

With no FILE, or when FILE is -, read standard input.

Mandatory arguments to long options are mandatory for short options too.
  -b, --binary          read in binary mode
  -c, --check           read checksums from the FILEs and check them
  -l, --length=BITS     digest length in bits; must not exceed the max for
                          the blake2 algorithm and must be a multiple of 8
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

The sums are computed as described in RFC 7693.
When checking, the input should be a former output of this program.
The default mode is to print a line with: checksum, a space,
a character indicating input mode ('*' for binary, ' ' for text
or where binary is insignificant), and name for each FILE.

Note: There is no difference between binary mode and text mode on GNU systems.

GNU coreutils online help: <https://www.gnu.org/software/coreutils/>
Report any translation bugs to <https://translationproject.org/team/>
Full documentation <https://www.gnu.org/software/coreutils/b2sum>
or available locally via: info '(coreutils) b2sum invocation'
"#
    .to_string()
}

/// The text of `b2sum --version` (stdout, exit 0). GNU names its package; gvnix names
/// itself, as `date`, `uname` and `sleep` do (NOTES.md, "Deliberate deviations").
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::B2sum as gvnix_applet_api::AppletImpl>::META)
}

#[cfg(test)]
pub(crate) fn matches_for(args: &[&str]) -> ArgMatches {
    let cmd = command();
    let argv: Vec<OsString> = std::iter::once("b2sum")
        .chain(args.iter().copied())
        .map(OsString::from)
        .collect();
    cmd.try_get_matches_from(argv)
        .unwrap_or_else(|e| panic!("clap must accept {args:?}: {e}"))
}

#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "b2sum".into(),
        args: args.iter().map(OsString::from).collect(),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::checksum::Algo;

    /// The parse itself is the core's and is tested there (`checksum::args`); this
    /// applet's own part is its text.
    #[test]
    fn help_lists_every_in_scope_option() {
        let h = help_text();
        for o in [
            "-b, --binary",
            "-c, --check",
            "-l, --length=BITS",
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
        assert!(h.ends_with("b2sum invocation'\n"));
        assert!(version_text().starts_with("b2sum (gvnix, GNU coreutils compatible) 9.4\n"));
    }

    /// The command is the family's for this program: GNU's options in GNU's order, and
    /// the family's `-l`, which the fixed-family programs do not have.
    #[test]
    fn command_is_the_familys() {
        command().debug_assert();
        let a = parse(&matches_for(&["--tag", "f"]), &ctx_for(&["--tag", "f"])).expect("parse");
        assert_eq!(a.algo(), Some(Algo::Blake2b { bits: 512 }));
        assert_eq!(
            a.mode(),
            Some(Mode::Compute {
                tagged: true,
                binary: true,
                zero: false
            })
        );
    }

    /// `-l` sets the digest length (spec card §2): `0` is 512, any other accepted value is
    /// the program's algorithm at that many bits.
    #[test]
    fn length_sets_the_algorithm() {
        let a = parse(&matches_for(&["-l", "256"]), &ctx_for(&["-l", "256"])).expect("parse");
        assert_eq!(a.algo(), Some(Algo::Blake2b { bits: 256 }));
        let a = parse(&matches_for(&["-l", "0"]), &ctx_for(&["-l", "0"])).expect("parse");
        assert_eq!(a.algo(), Some(Algo::Blake2b { bits: 512 }));
    }

    /// A length that is not a number, or not a multiple of 8, or over 512, is refused in
    /// parse (spec card §7 pitfall 6, measured against GNU 9.4): the messages are GNU's.
    /// A not-a-multiple length prints the `invalid length` line first and keeps the
    /// multiple-of-8 line as the final message (the core's `earlier`/`message` split).
    #[test]
    fn bad_lengths_are_refused() {
        let err = |args: &[&str]| match parse(&matches_for(args), &ctx_for(args)) {
            Ok(_) => panic!("{args:?} must be refused"),
            Err(e) => e,
        };
        // 7 and 513: two lines, `invalid length` then `length is not a multiple of 8`
        let e = err(&["-l", "7"]);
        assert_eq!(e.earlier.len(), 1);
        assert!(e.earlier[0].starts_with("invalid length: "), "{:?}", e);
        assert_eq!(e.message, "length is not a multiple of 8");
        // a length that is not a number: one line, the same wording
        let e = err(&["-l", "abc"]);
        assert!(e.earlier.is_empty(), "{:?}", e);
        assert!(e.message.starts_with("invalid length: "), "{:?}", e);
        // over 512: the maximum, naming BLAKE2b (GNU quotes it, as `quote_arg` does)
        let e = err(&["--length=1024"]);
        assert!(
            e.message.starts_with("maximum digest length for "),
            "{:?}",
            e
        );
        assert!(e.message.ends_with(" is 512 bits"), "{:?}", e);
        let e = err(&["-l", "513"]);
        assert_eq!(e.message, "length is not a multiple of 8", "{e:?}");
    }
}
