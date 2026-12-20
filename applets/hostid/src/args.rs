use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2): `--help`, `--version`. That is all: GNU 9.4's `hostid` has
// no other option and takes no operand.
//
// upstream: `vendor/uutils-coreutils/src/uu/hostid/src/hostid.rs`@
// dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uu_app`), adapted (08 §1.1): the same
// `infer_long_args(true)` is upstream's; `--help`/`--version` are declared as GNU's own
// long-only options because the core's auto-generated ones are not GNU's texts (`nproc`,
// `uname`, `dirname` do the same); and the operand position is GNU's, which accepts none at
// all (`hostid x` → `extra operand ‘x’`, exit 1).

/// What `--help`/`--version` asks for. glibc prints it inside the option loop and exits, so
/// it wins over an operand (measured: `hostid --help x` and `hostid x --help` both print
/// help).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

#[derive(Clone, Debug, Default)]
pub struct HostidArgs {
    /// Set only by `--help`/`--version`; then nothing else happens.
    pub display: Option<Display>,
}

mod options {
    pub const OPERAND: &str = "operand";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("hostid")
        // GNU 9.4's own summary line (`cargo xtask gnu-run hostid -- --help`).
        .about("Print the numeric identifier (in hexadecimal) for the current host.")
        // GNU's own usage line, without the `...`: the two options are the whole of it
        // (measured: `Usage: hostid [OPTION]`).
        .override_usage("hostid [OPTION]")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .args_override_self(true)
        .infer_long_args(true)
        .arg(
            Arg::new(HELP)
                .long(HELP)
                .action(ArgAction::SetTrue)
                .help("display this help and exit"),
        )
        .arg(
            Arg::new(VERSION)
                .long(VERSION)
                .action(ArgAction::SetTrue)
                .help("output version information and exit"),
        )
        // GNU hostid takes no operand: it exists so the core words the complaint GNU words
        // (`extra operand ‘x’`, exit 1). Hidden, because GNU's `--help` has no `Arguments`
        // section (`nproc`, `uname`, `dirname` do the same).
        .arg(
            Arg::new(OPERAND)
                .hide(true)
                .num_args(0..)
                .value_parser(value_parser!(OsString)),
        )
}

/// The text of `hostid --help` (stdout, exit 0).
pub fn help_text() -> String {
    command().render_help().to_string()
}

/// The text of `hostid --version` (stdout, exit 0), gvnix's own as in the other coreutils
/// applets (`nproc`, `echo`, `dirname`, `uname`).
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Hostid as gvnix_applet_api::AppletImpl>::META)
}

// upstream: src/uu/hostid `uumain` has no option handling of its own beyond clap's loop.
// Added from GNU 9.4 `hostid.c`: after the loop,
// `if (optind < argc) error (EXIT_FAILURE, 0, "extra operand %s", quote (argv[optind]))`,
// which names the **first** operand (measured: `hostid x y` → `extra operand ‘x’`).
pub fn parse(m: &clap::ArgMatches, _: &ParseCtx) -> Result<HostidArgs, UsageError> {
    use options::*;
    let display = if m.get_flag(HELP) {
        Some(Display::Help)
    } else if m.get_flag(VERSION) {
        Some(Display::Version)
    } else {
        None
    };
    if let Some(d) = display {
        return Ok(HostidArgs { display: Some(d) });
    }
    if let Some(extra) = m.get_many::<OsString>(OPERAND).into_iter().flatten().next() {
        return Err(UsageError::new(format!(
            "extra operand {}",
            quote_name(extra.as_os_str(), QuoteStyle::Locale)
        )));
    }
    Ok(HostidArgs { display: None })
}

/// What the core hands `parse()`: the arguments of this invocation (04 §8). `parse()` reads
/// none of them: the core validated every option it passed on. The tests build a `ParseCtx`
/// the way the core does (the `nproc`, `uname` pattern).
#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "hostid".into(),
        args: args.iter().map(OsString::from).collect(),
        ..Default::default()
    }
}

/// The matches the core would hand `parse()` for a vector it accepts — its own check, then
/// clap (04 §2). Vectors the core *rejects* are not reachable this way, so the usage errors
/// they produce are tested through `gvnix_applet_api::testing::run`, which runs the check.
#[cfg(test)]
pub(crate) fn matches_for(args: &[&str]) -> clap::ArgMatches {
    command()
        .try_get_matches_from(std::iter::once("hostid").chain(args.iter().copied()))
        .unwrap_or_else(|e| panic!("clap must accept {args:?}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first message of the usage error `args` produces, with its exit code and whether
    /// GNU's Try line goes with it.
    fn error_of(args: &[&str]) -> (String, Option<u8>, bool) {
        let m = matches_for(args);
        let e = parse(&m, &ctx_for(args)).expect_err(&format!("{args:?} is not a valid call"));
        (e.message.clone(), e.code, e.hint)
    }

    #[test]
    fn no_arguments_is_the_plain_run() {
        let m = matches_for(&[]);
        let a = parse(&m, &ctx_for(&[])).expect("no arguments");
        assert_eq!(a.display, None);
    }

    #[test]
    fn an_operand_is_the_first_one_named() {
        // GNU hostid.c: `error (EXIT_FAILURE, 0, "extra operand %s", quote (argv[optind]))`
        // then the Try line.
        for (args, want) in [
            (vec!["x"], "extra operand ‘x’"),
            (vec!["-"], "extra operand ‘-’"),
            (vec!["--", "x"], "extra operand ‘x’"),
            (vec!["x", "y"], "extra operand ‘x’"),
            (vec!["--", "--help"], "extra operand ‘--help’"),
            (vec!["--", "--"], "extra operand ‘--’"),
            (vec!["é"], "extra operand ‘é’"),
        ] {
            let (msg, code, hint) = error_of(&args);
            assert_eq!(msg, want, "{args:?}");
            assert_eq!(code, None, "{args:?}: the core's USAGE_EXIT (1)");
            assert!(hint, "{args:?}: GNU prints the Try line");
        }
    }

    #[test]
    fn help_and_version_are_recorded_and_win() {
        // glibc prints them from inside the option loop: an operand does not change that.
        for args in [&["--help"][..], &["x", "--help"][..], &["--help", "x"][..]] {
            let m = matches_for(args);
            assert_eq!(
                parse(&m, &ctx_for(args)).expect("help").display,
                Some(Display::Help),
                "{args:?}"
            );
        }
        let m = matches_for(&["--version"]);
        assert_eq!(
            parse(&m, &ctx_for(&["--version"]))
                .expect("version")
                .display,
            Some(Display::Version)
        );
    }

    #[test]
    fn help_text_lists_the_in_scope_options() {
        let h = help_text();
        for o in [
            "--help",
            "--version",
            "display this help and exit",
            "output version information and exit",
            "hostid [OPTION]",
            // GNU's summary line, in GNU's words (measured against `--help` in the image).
            "Print the numeric identifier (in hexadecimal) for the current host.",
        ] {
            assert!(h.contains(o), "{o} missing from --help:\n{h}");
        }
        // hostid takes no operand, so GNU's help has no `Arguments:` section either.
        assert!(!h.contains("Arguments:"), "--help lists an operand:\n{h}");
    }

    #[test]
    fn version_text_names_gvnix_and_the_gnu_reference() {
        let v = version_text();
        assert!(
            v.starts_with("hostid (gvnix, GNU coreutils compatible) 9.4\n"),
            "{v}"
        );
        assert!(v.contains("Tested against GNU coreutils 9.4"), "{v}");
    }
}
