use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2): `--help` and `--version`, GNU's texts. GNU 9.4's `arch`
// has no other option — `arch -x` is `invalid option -- 'x'` (glibc's wording, verified
// with `cargo xtask gnu-run arch -- -x`) — so `command()` declares exactly these two, as
// long-only flags like `uname`'s: `-h` and `-V` are invalid options for GNU (measured).

/// What a `--help`/`--version` option asks for (glibc prints it inside the option loop and
/// exits, so it wins over an extra operand and over anything after it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

#[derive(Clone, Debug)]
pub struct ArchArgs {
    /// Set instead of nothing when the invocation asked for `--help`/`--version`; GNU
    /// prints its own text and exits, and `run()` prints gvnix's.
    pub display: Option<Display>,
}

// upstream: src/uu/arch/src/arch.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uu_app`):
// `infer_long_args(true)` and the two long options; the ids and help wording follow GNU
// 9.4's help rows (`arch --help` in the reference container lists exactly
// `--help`/`--version`).
mod options {
    pub const OPERAND: &str = "operand";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

// upstream: src/uu/arch/src/arch.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uu_app`),
// adapted: `infer_long_args(true)` kept; `uucore::crate_version!`/`translate!` replaced by
// the long-only `--help`/`--version` declarations below and by `help_text()`/`version_text()`
// (no uucore dependency, 04 §1); the operands positional is GNU's complaint (`extra operand
// ‘x’`, spec card §7 pitfall 2), produced in `parse()` like `uname`'s.
pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("arch")
        .about("Print machine architecture.")
        .override_usage("arch [OPTION]...")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .args_override_self(true)
        .infer_long_args(true)
        .arg(
            Arg::new(OPERAND)
                .hide(true)
                .num_args(0..)
                .value_parser(value_parser!(OsString)),
        )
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
}

/// The text of `arch --help` (stdout, exit 0). G11 asks for every in-scope option to be
/// listed; the wording follows GNU's option rows, as `uname`'s does.
pub fn help_text() -> String {
    command().render_help().to_string()
}

/// The text of `arch --version` (stdout, exit 0). GNU prints its package and copyright;
/// gvnix names itself, as the `uname`, `echo`, `sleep` and `dirname` applets do.
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Arch as gvnix_applet_api::AppletImpl>::META)
}

// upstream: src/uu/arch/src/arch.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uumain`),
// adapted: upstream has no operand check and takes the machine from `platform_info`; GNU
// 9.4 rejects any operand with `extra operand ‘x’` (spec card §7 pitfall 2, measured), and
// the machine comes from `ctx.uname()` in `run()` (spec card §1). Every option error was
// reported by the core's glibc model before clap ran (04 §2).
pub fn parse(m: &clap::ArgMatches, _: &ParseCtx) -> Result<ArchArgs, UsageError> {
    use options::*;
    // glibc prints `--help`/`--version` from inside the option loop and exits, before it
    // looks at the operands (04 §2 keeps the order; `uname` resolved the same case).
    let display = if m.get_flag(HELP) {
        Some(Display::Help)
    } else if m.get_flag(VERSION) {
        Some(Display::Version)
    } else {
        None
    };
    if let Some(d) = display {
        return Ok(ArchArgs { display: Some(d) });
    }
    // GNU names only the first extra operand and stops.
    if let Some(extra) = m.get_many::<OsString>(OPERAND).and_then(|mut v| v.next()) {
        return Err(UsageError::new(format!(
            "extra operand {}",
            quote_name(extra, QuoteStyle::Locale)
        )));
    }
    Ok(ArchArgs { display: None })
}

/// What the core hands `parse()`: the arguments of this invocation (04 §8). `parse()` does
/// not read them: every option in what it is given is already validated. The tests build a
/// `ParseCtx` the way the core does.
#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "arch".into(),
        args: args.iter().map(OsString::from).collect(),
        ..Default::default()
    }
}

/// The matches the core would hand `parse()` for a vector it accepts — its own check, then
/// clap (04 §2). Vectors the core *rejects* are not reachable this way, so the usage errors
/// they produce are tested through `gvnix_applet_api::testing::run`, which runs the check.
#[cfg(test)]
pub(crate) fn matches_for(args: &[&str]) -> ArgMatches {
    command()
        .try_get_matches_from(std::iter::once("arch").chain(args.iter().copied()))
        .expect("arch accepts every argument vector the core would pass on")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> ArchArgs {
        parse(&matches_for(args), &ctx_for(args)).expect("parse")
    }

    /// `--help`/`--version` end option processing and are printed by `run()` (04 §2). GNU
    /// accepts every unambiguous abbreviation of the two long options (`--he`, `--v`, …),
    /// which `infer_long_args` gives for free — checked with `cargo xtask gnu-run arch`.
    #[test]
    fn help_and_version_are_reported_to_run() {
        for f in ["--help", "--he", "--h"] {
            assert_eq!(p(&[f]).display, Some(Display::Help), "{f}");
        }
        for f in ["--version", "--vers", "--v"] {
            assert_eq!(p(&[f]).display, Some(Display::Version), "{f}");
        }
        // glibc has printed and exited, so an operand after it does not matter
        assert_eq!(p(&["x", "--help"]).display, Some(Display::Help));
        assert_eq!(p(&["--help", "x"]).display, Some(Display::Help));
        assert_eq!(
            p(&["--version", "--version"]).display,
            Some(Display::Version)
        );
        // `-h` and `-V` are not options of GNU arch: they are the core's usage errors
        for f in ["-h", "-V"] {
            assert!(
                command().try_get_matches_from(["arch", f]).is_err(),
                "{f} is not an option"
            );
        }
    }

    /// GNU 9.4 answers `extra operand ‘x’` for any operand, quoting it in the locale style
    /// (spec card §7 pitfall 2). `--` ends option parsing, so an operand after it is one.
    #[test]
    fn operands_are_rejected_like_gnu() {
        for (args, want) in [
            (vec!["x"], "extra operand ‘x’"),
            (vec!["--", "x"], "extra operand ‘x’"),
            (vec!["x", "y"], "extra operand ‘x’"),
            (vec!["-"], "extra operand ‘-’"),
            (vec!["a b"], "extra operand ‘a b’"),
        ] {
            let e = parse(&matches_for(&args), &ctx_for(&args)).expect_err("usage error");
            assert_eq!(e.message, want, "{args:?}");
        }
    }

    /// A plain invocation is no error: no display, nothing to reject.
    #[test]
    fn the_plain_call_and_dashes_only_parse_clean() {
        assert_eq!(p(&[]).display, None);
        assert_eq!(p(&["--"]).display, None);
    }

    /// `--help` must list every in-scope option (G11), and say what the applet does.
    #[test]
    fn help_text_lists_the_in_scope_options() {
        let h = help_text();
        for o in ["--help", "--version"] {
            assert!(h.contains(o), "{o} missing from --help:\n{h}");
        }
        assert!(
            h.contains("machine architecture"),
            "--help must say what the applet does:\n{h}"
        );
    }

    #[test]
    fn version_text_names_the_applet_and_version() {
        assert!(version_text().starts_with(&String::from(
            "arch (gvnix, GNU coreutils compatible) 9.4\n"
        )));
    }
}
