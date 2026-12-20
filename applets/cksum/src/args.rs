use gvnix_applet_api::checksum::{self, Family, Program};
use gvnix_applet_api::prelude::*;

// api-0.110: the option loop, the checks after it and the clap command are the core's
// `gvnix_applet_api::checksum` (08 §1.1 approach 3: it starts from upstream's `uu_app()` and
// keeps GNU's option names and order). What is `cksum`'s own is below: its `Program` (name,
// `Family::Cksum`, GNU's `--help` text, gvnix's `--version`).
//
// In-scope flags (spec card §2), all of them the family's `parse` implements:
//
//   FILE…                the operands; none, or `-`, is the stage input
//   -a, --algorithm=TYPE bsd, sysv, crc (the default), md5, sha1, sha224, sha256, sha384,
//                        sha512, blake2b, sm3
//   --base64             the digest in base64, not hex
//   -c, --check          verify a list (the algorithm from each line's tag)
//   -l, --length=BITS    with `-a blake2b` only
//   --raw                the raw binary digest
//   --tag                BSD-style output (the default for `cksum`)
//   --untagged           GNU-style `HASH  FILE`
//   -z, --zero           NUL after each line, no name escaping
//   --ignore-missing, --quiet, --status, --strict, -w, --warn   check-mode options
//   --help, --version    GNU's texts
//
// Out of scope (spec card §3): `--debug`, which names the hardware implementation that
// computed the CRC. It stays in `command()` (so `--help` lists it) and `checksum::parse`
// answers `UsageError::unsupported("--debug")` for `Family::Cksum`.

/// This applet's arguments are the family's.
pub use checksum::ChecksumArgs as CksumArgs;

/// `cksum` as the checksum module knows it (api-0.110).
pub const PROGRAM: Program = Program {
    name: "cksum",
    family: Family::Cksum,
    usage: "Usage: cksum [OPTION]... [FILE]...",
    about: "Print or verify checksums.",
    help: help_text,
    version: version_text,
};

pub fn command() -> clap::Command {
    // GNU's `getopt_long` matches a unique abbreviation of a long option (`--alg=md5` is
    // `--algorithm=md5`, measured); the core's family builder sets clap's `infer_long_args`
    // for every checksum program, and 04 §8 asks each `command()` to hold it, so it is stated
    // here too — setting it twice is clap's own no-op.
    checksum::command(&PROGRAM).infer_long_args(true)
}

pub fn parse(m: &clap::ArgMatches, c: &ParseCtx) -> Result<CksumArgs, UsageError> {
    checksum::parse(&PROGRAM, m, c)
}

/// The text of `cksum --help` (stdout, exit 0): GNU 9.4's own, so the two agree byte for
/// byte. The golden case `cksum-help` is recorded from the reference.
pub fn help_text() -> String {
    r#"Usage: cksum [OPTION]... [FILE]...
Print or verify checksums.
By default use the 32 bit CRC algorithm.

With no FILE, or when FILE is -, read standard input.

Mandatory arguments to long options are mandatory for short options too.
  -a, --algorithm=TYPE  select the digest type to use.  See DIGEST below.
      --base64          emit base64-encoded digests, not hexadecimal
  -c, --check           read checksums from the FILEs and check them
  -l, --length=BITS     digest length in bits; must not exceed the max for
                          the blake2 algorithm and must be a multiple of 8
      --raw             emit a raw binary digest, not hexadecimal
      --tag             create a BSD-style checksum (the default)
      --untagged        create a reversed style checksum, without digest type
  -z, --zero            end each output line with NUL, not newline,
                          and disable file name escaping

The following five options are useful only when verifying checksums:
      --ignore-missing  don't fail or report status for missing files
      --quiet           don't print OK for each successfully verified file
      --status          don't output anything, status code shows success
      --strict          exit non-zero for improperly formatted checksum lines
  -w, --warn            warn about improperly formatted checksum lines

      --debug           indicate which implementation used
      --help        display this help and exit
      --version     output version information and exit

DIGEST determines the digest algorithm and default output format:
  sysv      (equivalent to sum -s)
  bsd       (equivalent to sum -r)
  crc       (equivalent to cksum)
  md5       (equivalent to md5sum)
  sha1      (equivalent to sha1sum)
  sha224    (equivalent to sha224sum)
  sha256    (equivalent to sha256sum)
  sha384    (equivalent to sha384sum)
  sha512    (equivalent to sha512sum)
  blake2b   (equivalent to b2sum)
  sm3       (only available through cksum)

When checking, the input should be a former output of this program,
or equivalent standalone program.

GNU coreutils online help: <https://www.gnu.org/software/coreutils/>
Report any translation bugs to <https://translationproject.org/team/>
Full documentation <https://www.gnu.org/software/coreutils/cksum>
or available locally via: info '(coreutils) cksum invocation'
"#
    .to_string()
}

/// The text of `cksum --version` (stdout, exit 0). GNU names its package; gvnix names
/// itself, as `sha256sum`, `date`, `uname` and `sleep` do (NOTES.md, "Deliberate deviations").
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Cksum as gvnix_applet_api::AppletImpl>::META)
}

#[cfg(test)]
pub(crate) fn matches_for(args: &[&str]) -> ArgMatches {
    let cmd = command();
    let argv: Vec<OsString> = std::iter::once("cksum")
        .chain(args.iter().copied())
        .map(OsString::from)
        .collect();
    cmd.try_get_matches_from(argv)
        .unwrap_or_else(|e| panic!("clap must accept {args:?}: {e}"))
}

#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "cksum".into(),
        args: args.iter().map(OsString::from).collect(),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::checksum::{Algo, ChecksumArgs, Encoding, Mode};

    fn p(args: &[&str]) -> CksumArgs {
        parse(&matches_for(args), &ctx_for(args)).expect("parse")
    }

    fn err(args: &[&str]) -> UsageError {
        match parse(&matches_for(args), &ctx_for(args)) {
            Ok(a) => panic!("{args:?} → {a:?}"),
            Err(e) => e,
        }
    }

    /// The parse itself is the core's and is tested there (`checksum::args`, where the
    /// `Family::Cksum` cases live); this applet's own part is its `Program` text and that
    /// the family's `parse` reads it as `cksum`.
    #[test]
    fn help_lists_every_in_scope_option() {
        let h = help_text();
        for o in [
            "-a, --algorithm=TYPE",
            "--base64",
            "-c, --check",
            "-l, --length=BITS",
            "--raw",
            "--tag",
            "--untagged",
            "-z, --zero",
            "--ignore-missing",
            "--quiet",
            "--status",
            "--strict",
            "-w, --warn",
            "--debug",
            "--help",
            "--version",
        ] {
            assert!(h.contains(o), "missing {o}");
        }
        for name in [
            "sysv", "bsd", "crc", "md5", "sha1", "sha224", "sha256", "sha384", "sha512", "blake2b",
            "sm3",
        ] {
            assert!(h.contains(&format!("  {name}")), "DIGEST lacks {name}");
        }
        assert!(h.ends_with("(coreutils) cksum invocation'\n"));
        assert!(version_text().starts_with("cksum (gvnix, GNU coreutils compatible) 9.4\n"));
    }

    /// The default algorithm is the CRC, and `--untagged` is what makes `cksum` print
    /// `HASH SIZE FILE` (spec card §7 pitfall 1-2).
    #[test]
    fn the_default_is_the_crc_untagged() {
        match p(&["f"]) {
            ChecksumArgs::Run {
                algo,
                mode,
                algo_given,
                encoding,
                ..
            } => {
                assert_eq!(algo, Algo::Crc);
                assert!(!algo_given);
                assert_eq!(encoding, Encoding::Hex);
                assert_eq!(
                    mode,
                    Mode::Compute {
                        // `cksum` prints its checksums in the `CRC SIZE FILE` form whatever
                        // `--tag` says (measured: `cksum -a crc --tag f` is unchanged).
                        tagged: true,
                        binary: false,
                        zero: false,
                    }
                );
            }
            other => panic!("{other:?}"),
        }
        let ChecksumArgs::Run { mode, .. } = p(&["--untagged", "-a", "md5", "f"]) else {
            panic!()
        };
        assert_eq!(
            mode,
            Mode::Compute {
                tagged: false,
                binary: false,
                zero: false
            }
        );
    }

    /// `-a` chooses the algorithm, `-l` the BLAKE2b length (spec card §2).
    #[test]
    fn algorithm_and_length() {
        for (a, want) in [
            ("bsd", Algo::Bsd),
            ("sysv", Algo::Sysv),
            ("crc", Algo::Crc),
            ("md5", Algo::Md5),
            ("sha1", Algo::Sha1),
            ("sha224", Algo::Sha224),
            ("sha256", Algo::Sha256),
            ("sha384", Algo::Sha384),
            ("sha512", Algo::Sha512),
            ("sm3", Algo::Sm3),
        ] {
            let ChecksumArgs::Run { algo, .. } = p(&["-a", a, "f"]) else {
                panic!("{a}")
            };
            assert_eq!(algo, want, "-a {a}");
        }
        let ChecksumArgs::Run { algo, .. } = p(&["-a", "blake2b", "-l", "256", "f"]) else {
            panic!()
        };
        assert_eq!(algo, Algo::Blake2b { bits: 256 });
    }

    /// `--base64` and `--raw` choose the encoding; both together is GNU's error.
    #[test]
    fn encodings() {
        for (args, want) in [
            (vec!["--base64", "-a", "sha256", "f"], Encoding::Base64),
            (vec!["--raw", "-a", "md5", "f"], Encoding::Raw),
            (vec!["-a", "md5", "f"], Encoding::Hex),
        ] {
            let ChecksumArgs::Run { encoding, .. } = p(&args) else {
                panic!("{args:?}")
            };
            assert_eq!(encoding, want, "{args:?}");
        }
        let e = err(&["--base64", "--raw", "-a", "md5", "f"]);
        assert!(
            e.message
                .contains("--base64 and --raw are mutually exclusive"),
            "{e:?}"
        );
    }

    /// Spec card §3: `--debug` is refused, and named by `--help`.
    #[test]
    fn debug_is_refused() {
        let e = err(&["--debug", "f"]);
        assert!(
            e.message.contains("--debug") || format!("{e:?}").contains("--debug"),
            "{e:?}"
        );
    }

    /// Spec card §7 pitfall 4 and 5: `-l` without `-a blake2b`, and a bad `-a` type.
    #[test]
    fn the_measured_usage_errors() {
        let e = err(&["-l", "256", "f"]);
        assert!(
            e.message
                .contains("--length is only supported with --algorithm=blake2b"),
            "{e:?}"
        );
        let e = err(&["-a", "bogus", "f"]);
        assert!(e.message.contains("invalid argument"), "{e:?}");
        assert!(e.message.contains("Valid arguments are:"), "{e:?}");
        assert!(e.message.contains("sm3"), "{e:?}");
        // `-c` with one of the three checksums (measured 2026-12-03, no Try line, exit 1)
        let e = err(&["-c", "-a", "crc", "l"]);
        assert!(
            e.message
                .contains("--check is not supported with --algorithm={bsd,sysv,crc}"),
            "{e:?}"
        );
    }

    /// `--help` and `--version` short-circuit whatever else is on the line.
    #[test]
    fn display_wins() {
        assert_eq!(
            p(&["--help"]),
            ChecksumArgs::Display(checksum::Display::Help)
        );
        assert_eq!(
            p(&["--version", "f"]),
            ChecksumArgs::Display(checksum::Display::Version)
        );
    }

    /// The command is the family's for this program: GNU's options in GNU's order.
    #[test]
    fn command_is_the_familys() {
        command().debug_assert();
        let a = p(&["-a", "md5", "--tag", "f"]);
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
