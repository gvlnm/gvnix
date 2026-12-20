use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2). There are none to parse: GNU ignores every argument
// (`Usage: false [ignored command line arguments]`), and `--help`/`--version` are recognised
// only when the sole argument. Spec card §3: `false` is a `VERBATIM_ARGS` applet, so no word
// is ever an option error and the core's reserved options only come after `--gvnix`.
//   ARG…                — ignored, all of them
//   --help / --version  — only when it is the sole argument: GNU's text, exit 1

mod options {
    pub const ARG: &str = "ARG";
}

/// GNU's two long options, recognised only when one of them is the sole argument (spec
/// card §2). They are spelled exactly: GNU does not abbreviate (`--vers`, §7).
pub const HELP_OPT: &str = "--help";
pub const VERSION_OPT: &str = "--version";

/// What a lone `--help`/`--version` argument asks for. Unlike `true`, GNU prints the text and
/// still exits 1 (spec card §2), so this is the only difference between the two applets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

#[derive(Clone, Debug)]
pub struct FalseArgs {
    /// Set only when the only argument is `--help` or `--version`. Nothing else about the
    /// arguments is recorded: GNU ignores all of them, so `run()` has nothing to consult.
    pub display: Option<Display>,
}

// upstream: src/uu/false/src/false.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uu_app`),
// adapted: upstream's command declares `--help`/`--version` with clap's `ArgAction::Help`
// and `ArgAction::Version` and no positional. Neither is possible here — `false --help x` and
// `false --bogus` must both be accepted silently (spec card §2, §7), and clap's help action
// would exit 0 where GNU exits 1. Like `echo` and `true` (04 §8), a `VERBATIM_ARGS` applet
// declares no options at all: one positional that swallows every word, so the core's clap pass
// accepts every argument vector instead of reporting "unknown argument". `parse()` reads the
// arguments from `ctx.args`, not from these matches (api-0.3). The option spellings upstream
// keeps for its help text are the ones in `HELP` below, GNU's text byte for byte.
pub fn command() -> clap::Command {
    clap::Command::new("false")
        .about("Exit with a status code indicating failure.")
        .override_usage("false [ignored command line arguments]\n  or:  false OPTION")
        .infer_long_args(true)
        .trailing_var_arg(true)
        .allow_hyphen_values(true)
        .disable_help_flag(true)
        .disable_version_flag(true)
        .arg(
            Arg::new(options::ARG)
                .action(ArgAction::Append)
                .value_parser(value_parser!(OsString)),
        )
}

// upstream: fresh (08 §1.1 approach 4): GNU coreutils 9.4's own `false --help` text, recorded
// from the reference image (`cargo xtask gnu-run false -- --help`, 675 bytes — `true`'s is 670,
// the five-byte difference is `failure` for `success`). Upstream renders this with clap's
// template instead, which is not GNU's text; GNU wins, so the bytes are pinned here.
// See UPSTREAM.md.
///
/// It lists both in-scope long options (spec card §2), which is what G11 checks.
const HELP: &str = r#"Usage: false [ignored command line arguments]
  or:  false OPTION
Exit with a status code indicating failure.

      --help        display this help and exit
      --version     output version information and exit

NOTE: your shell may have its own version of false, which usually supersedes
the version described here.  Please refer to your shell's documentation
for details about the options it supports.

GNU coreutils online help: <https://www.gnu.org/software/coreutils/>
Report any translation bugs to <https://translationproject.org/team/>
Full documentation <https://www.gnu.org/software/coreutils/false>
or available locally via: info '(coreutils) false invocation'
"#;

/// The text of `false --help` (stdout, exit 1): GNU 9.4's, byte for byte.
pub fn help_text() -> String {
    HELP.to_string()
}

/// The text of `false --version` (stdout, exit 1). gvnix's banner, as in every applet
/// (`true`, `echo`, `dirname`): GNU's names the GNU package and Jim Meyering instead.
/// NOTES.md, "Deliberate deviations".
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::False as gvnix_applet_api::AppletImpl>::META)
}

// upstream: src/uu/false/src/false.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uumain`):
// the same decision, in `src/upstream/uumain.rs`. Adapted: the result goes into `FalseArgs`
// and `run()` writes the text through `StageIo` instead of process stdout, because the exit
// code is the applet's.
pub fn parse(_: &clap::ArgMatches, ctx: &ParseCtx) -> Result<FalseArgs, UsageError> {
    // A `VERBATIM_ARGS` applet reads its arguments here, not from the clap matches: clap is
    // not a GNU parser and drops a leading `--` (04 §8, api-0.3, as in `echo`).
    Ok(FalseArgs {
        display: crate::upstream::request(&ctx.args),
    })
}

/// The text `run()` writes for this request.
pub fn text(d: Display) -> String {
    match d {
        Display::Help => help_text(),
        Display::Version => version_text(),
    }
}

/// What `HELP` must contain for G11 (`spec.in_scope_options()` reads spec card §2).
#[cfg(test)]
const IN_SCOPE_OPTIONS: [&str; 2] = [HELP_OPT, VERSION_OPT];

/// The text the core hands `parse()`: the arguments of this invocation, unmodified (04 §8).
#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "false".into(),
        args: args.iter().map(OsString::from).collect(),
        ..Default::default()
    }
}

/// The matches the core would hand `parse()` (it always runs clap first).
#[cfg(test)]
pub(crate) fn matches_for(args: &[&str]) -> ArgMatches {
    command()
        .try_get_matches_from(std::iter::once("false").chain(args.iter().copied()))
        .expect("false accepts every argument vector")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The whole of `false`'s argument reading: `display` is set for exactly two vectors.
    fn d(args: &[&str]) -> Option<Display> {
        crate::upstream::request(&args.iter().map(OsString::from).collect::<Vec<_>>())
    }

    #[test]
    fn help_and_version_only_when_sole_argument() {
        assert_eq!(d(&["--help"]), Some(Display::Help));
        assert_eq!(d(&["--version"]), Some(Display::Version));
        // spec card §7: with anything else beside them, `false` prints nothing.
        assert_eq!(d(&["--help", "--bogus"]), None);
        assert_eq!(d(&["--bogus", "--help"]), None);
        assert_eq!(d(&["--help", "--version"]), None);
        assert_eq!(d(&["--version", "--help"]), None);
        assert_eq!(d(&["--help", "--help"]), None);
        assert_eq!(d(&["--"]), None);
        assert_eq!(d(&[]), None);
        // an empty argument is an argument, not the absence of one
        assert_eq!(d(&[""]), None);
        assert_eq!(d(&["", "--help"]), None);
    }

    /// Spec card §7: "GNU does not abbreviate here" — `--vers` and `--he` print nothing, so
    /// neither does a long-abbreviation rule (`-h`/`-V` are not options either; upstream's
    /// `test_short_options` asserts exactly this).
    #[test]
    fn no_abbreviation_and_no_short_options() {
        for a in [
            "--vers",
            "--ver",
            "--v",
            "--he",
            "--h",
            "-h",
            "-V",
            "--HELP",
            "--Version",
        ] {
            assert_eq!(d(&[a]), None, "{a} is not an option of GNU false");
        }
    }

    /// Spec card §2 row 1: every argument is ignored, so none of them is ever refused.
    #[test]
    fn every_other_word_is_ignored_data() {
        for args in [
            vec![],
            vec!["a"],
            vec!["a", "b"],
            vec!["--bogus"],
            vec!["-x"],
            vec!["a", "--bogus", "-x"],
            vec!["--"],
            vec!["--", "--help"],
            vec!["-"],
            vec![""],
            vec!["--sql", "x"],
            vec!["-n", "--emit", "jsonl"],
            vec!["--version", "--version", "--version"],
            vec!["18446744073709551615"],
        ] {
            assert_eq!(d(&args), None, "{args:?}");
            // and the core's clap pass accepts all of them
            let m = matches_for(&args);
            let a = parse(&m, &ctx_for(&args)).expect("false never reports a usage error");
            assert_eq!(a.display, None, "{args:?}");
        }
    }

    #[test]
    fn parse_reads_ctx_args_not_the_clap_matches() {
        // The matches are built with `allow_hyphen_values`, so clap keeps the words, but the
        // only reading that matters comes from `ctx.args` (04 §8). A leading `--`, which
        // clap would drop, is still just an ignored argument for us.
        let m = matches_for(&["--", "--help"]);
        let a = parse(&m, &ctx_for(&["--", "--help"])).expect("parse");
        assert_eq!(a.display, None);
        let m = matches_for(&["--help"]);
        let a = parse(&m, &ctx_for(&["--help"])).expect("parse");
        assert_eq!(a.display, Some(Display::Help));
    }

    #[test]
    fn help_text_lists_the_in_scope_options() {
        for o in IN_SCOPE_OPTIONS {
            assert!(HELP.contains(o), "{o} missing from --help:\n{HELP}");
        }
        // spec card §7: our own usage line, and the name we were invoked as is always
        // `false` (never `/usr/bin/false`). It says failure, not success — the one word that
        // separates this text from `true`'s.
        assert!(
            HELP.starts_with(
                "Usage: false [ignored command line arguments]\n  or:  false OPTION\n"
            )
        );
        assert!(HELP.contains("Exit with a status code indicating failure."));
        assert!(
            !HELP.contains("success"),
            "true's wording leaked in: {HELP}"
        );
        assert!(!HELP.contains("/usr/bin/"));
        assert_eq!(HELP.len(), 675, "GNU's --help is 675 bytes");
    }

    #[test]
    fn version_text_names_gvnix_and_the_applet_version() {
        let v = version_text();
        assert!(v.starts_with(&String::from("false (gvnix, GNU coreutils compatible) 9.4")));
        assert!(v.contains("NO WARRANTY, to the extent permitted by law."));
        assert!(!v.contains("GNU coreutils) 9.4"), "not GNU's banner: {v}");
        assert!(!v.contains("Meyering"), "not GNU's author line: {v}");
    }

    #[test]
    fn text_selects_the_two_displays() {
        assert_eq!(text(Display::Help), help_text());
        assert_eq!(text(Display::Version), version_text());
    }
}
