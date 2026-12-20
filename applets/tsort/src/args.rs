use gvnix_applet_api::prelude::*;

// In-scope options (spec card §2): the `FILE` operand and nothing else — `tsort` has no
// short options at all (`tsort -w` is `invalid option -- 'w'`, measured at the pinned
// binary), and `--help`/`--version` are long-only. `command()` starts from upstream's
// `uu_app()` (`src/uu/tsort/src/tsort.rs`), keeping its `infer_long_args(true)` (glibc's
// `getopt_long` matches an abbreviation: `--he` is `--help`) and its `Append` operand used
// to find the extra operand, and dropping what GNU 9.4 does not have: upstream's hidden
// `-w` no-op ("needed for POSIX compatibility") and clap's automatic `-h`/`-V`, which GNU
// answers with `invalid option -- 'h'`.

/// What a `--help`/`--version` option asks for. glibc handles both inside the option loop
/// and exits, so nothing after them is looked at: `tsort --version a b` prints the version,
// `tsort a b --version` prints the version too, because glibc permutes the operand after
/// the options and the loop ends first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// A run: `None` reads the stage input, `Some(f)` the operand `f` (`-` also means the stage
/// input, as `tsort.c`'s `is_stdin` does).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TsortArgs {
    /// `--help` or `--version`: print and exit 0 (glibc does this inside the option loop).
    Display(Display),
    Run(Invocation),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invocation {
    /// Zero or one operand; the extra-operand check below is what keeps it to one.
    pub operands: Vec<OsString>,
}

// upstream: src/uu/tsort/src/tsort.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`mod
// options`, `uu_app`) — the same ids and names.
mod options {
    pub const FILE: &str = "file";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

// upstream: src/uu/tsort/src/tsort.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uu_app`).
// Kept: the ids, the long names, `infer_long_args(true)`, the `Append` operand argument that
// the extra-operand check reads. Changed: GNU 9.4's English texts instead of
// `uucore::translate!`, GNU's usage line (`Usage: tsort [OPTION] [FILE]`) with the operand
// hidden because that line already names it (as in `dirname`), upstream's hidden `-w` no-op
// left out (GNU 9.4 has no `-w`), `--help`/`--version` as long-only flags, and no
// `default_value("-")` — the operand list is left empty so `StageIo::open_operands` decides
// what "no operand" reads (04 §9).
pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("tsort")
        .about(
            "Write totally ordered list consistent with the partial ordering in FILE.\n\n\
             With no FILE, or when FILE is -, read standard input.",
        )
        .override_usage("tsort [OPTION] [FILE]")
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
        .arg(
            Arg::new(FILE)
                .hide(true)
                .action(ArgAction::Append)
                .value_parser(value_parser!(OsString)),
        )
}

/// The text of `tsort --help` (stdout, exit 0): clap's rendering of the definition above,
/// which carries every in-scope option (G11).
pub fn help_text() -> String {
    command().render_help().to_string()
}

/// The text of `tsort --version` (stdout, exit 0). GNU prints `tsort (GNU coreutils) 9.4`
/// with its copyright and its `Written by` line; gvnix names itself, as `dirname` and `base64`
/// do.
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Tsort as gvnix_applet_api::AppletImpl>::META)
}

// upstream: src/uu/tsort/src/tsort.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uumain`'s
// operand read and its "second operand is an error" check), with GNU 9.4's wording: the
// operand is taken after the option loop, and only a *second* one is named.
pub fn parse(m: &clap::ArgMatches, c: &ParseCtx) -> Result<TsortArgs, UsageError> {
    use options::*;
    // glibc handles `--help`/`--version` inside the option loop, where it reads the arguments
    // left to right and exits at the first one it meets: `tsort --help --version` is the help,
    // `--version --help` the version (measured at the pinned binary). `ParseCtx::args` is the
    // argv the core walked up to and including that option (04 §2, api-0.4), which is the
    // order GNU saw; the flags say which were *given*, not which came first, and are only the
    // fallback for a caller that hands matches with no argv behind them.
    let display = first_display(&c.args)
        .or_else(|| m.get_flag(HELP).then_some(Display::Help))
        .or_else(|| m.get_flag(VERSION).then_some(Display::Version));
    if let Some(d) = display {
        return Ok(TsortArgs::Display(d));
    }
    // GNU 9.4 `tsort.c`, after the option loop:
    //     if (1 < argc - optind) { error (0, 0, _("extra operand %s"), quote (argv[optind + 1]));
    //                              usage (EXIT_FAILURE); }
    // So the *second* operand is named, in `quote()` style (‘x’), and the exit is 1 with the
    // `Try 'tsort --help'` line the core adds for a `UsageError`.
    let operands: Vec<OsString> = m
        .get_many::<OsString>(FILE)
        .into_iter()
        .flatten()
        .cloned()
        .collect();
    if let Some(extra) = operands.get(1) {
        return Err(UsageError::new(format!(
            "extra operand {}",
            quote_name(extra, QuoteStyle::Locale)
        )));
    }
    Ok(TsortArgs::Run(Invocation { operands }))
}

/// The first `--help`/`--version` in the arguments, the way glibc's option loop meets them:
/// an abbreviation of a long option name is that option (`--he`, `--v`; `infer_long_args`), a
/// `--` ends the options, and a single `-` is an operand, not an option.
fn first_display(args: &[OsString]) -> Option<Display> {
    let mut operands_only = false;
    for a in args {
        // Both options are pure ASCII, so an argument that is not valid UTF-8 cannot be one
        // of them and needs no decoding; keeping the bytes means no lossy conversion here
        // (and the core's own option check has already refused such an argument).
        let Some(s) = a.to_str() else {
            continue;
        };
        if operands_only {
            continue;
        }
        if s == "--" {
            operands_only = true;
            continue;
        }
        // Long options only, and neither takes a value, so `--help=x` is not one of them.
        let Some(name) = s
            .strip_prefix("--")
            .filter(|n| !n.is_empty() && !n.contains('='))
        else {
            continue;
        };
        let help = "help".starts_with(name);
        let version = "version".starts_with(name);
        // An abbreviation that matches neither, or both, is not this option: the core's own
        // option check has already refused it, so `parse()` never sees it.
        if help == version {
            continue;
        }
        return Some(if help {
            Display::Help
        } else {
            Display::Version
        });
    }
    None
}

/// What the core hands `parse()`: the arguments of this invocation (04 §8). The tests build
/// a `ParseCtx` the way the core does.
#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "tsort".into(),
        args: args.iter().map(OsString::from).collect(),
        ..Default::default()
    }
}

/// The matches the core would hand `parse()` for a vector it accepts — its option check
/// first, then clap (04 §2). Vectors the core *rejects* are not reachable this way, so the
/// usage errors they produce are tested through `gvnix_applet_api::testing::run`, which runs
/// the check.
#[cfg(test)]
pub(crate) fn matches_for(args: &[&str]) -> ArgMatches {
    command()
        .try_get_matches_from(std::iter::once("tsort").chain(args.iter().copied()))
        .expect("args")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> TsortArgs {
        parse(&matches_for(args), &ctx_for(args)).expect("parse")
    }

    fn operands(args: &[&str]) -> Vec<OsString> {
        match p(args) {
            TsortArgs::Run(i) => i.operands,
            other => panic!("{args:?}: {other:?}"),
        }
    }

    #[test]
    fn no_arguments_run_on_the_stage_input() {
        assert_eq!(p(&[]), TsortArgs::Run(Invocation { operands: vec![] }));
        assert_eq!(p(&[]), p(&["--"]));
    }

    #[test]
    fn one_operand_of_any_shape() {
        assert_eq!(operands(&["a.txt"]), vec![OsString::from("a.txt")]);
        assert_eq!(operands(&["-"]), vec![OsString::from("-")]);
        assert_eq!(operands(&["./-"]), vec![OsString::from("./-")]);
        // after `--` everything is data, a flag or not
        assert_eq!(operands(&["--", "-w"]), vec![OsString::from("-w")]);
        assert_eq!(operands(&["--", "--help"]), vec![OsString::from("--help")]);
    }

    /// glibc permutes: an option after an operand is still an option, so clap's default
    /// (non-`trailing_var_arg`) positional handling is the one that matches.
    #[test]
    fn options_are_read_after_an_operand() {
        assert_eq!(
            p(&["a.txt", "--help"]),
            TsortArgs::Display(Display::Help),
            "GNU answers `--help`, not `extra operand`"
        );
        assert_eq!(
            p(&["a.txt", "b.txt", "--version"]),
            TsortArgs::Display(Display::Version),
            "the option ends the walk before the operand check"
        );
    }

    #[test]
    fn a_second_operand_is_gnu_s_extra_operand() {
        for (args, want) in [
            (vec!["a", "b"], "extra operand ‘b’"),
            (vec!["a", "b", "c"], "extra operand ‘b’"),
            (vec!["-", "-"], "extra operand ‘-’"),
            (vec!["a", "b c"], "extra operand ‘b c’"),
        ] {
            let e = parse(&matches_for(&args), &ctx_for(&args)).expect_err("extra");
            assert_eq!(e.message, want, "{args:?}");
        }
    }

    /// G11: the help names every in-scope option, on GNU's usage line, and does not invent a
    /// short flag GNU does not have.
    #[test]
    fn the_help_lists_what_the_card_puts_in_scope() {
        let text = help_text();
        assert!(text.contains("Usage: tsort [OPTION] [FILE]"), "{text}");
        assert!(text.contains("--help"), "{text}");
        assert!(text.contains("--version"), "{text}");
        assert!(
            text.contains("Write totally ordered list consistent with the partial ordering"),
            "{text}"
        );
        assert!(!text.contains("-h,"), "GNU has no -h: {text}");
        assert!(!text.contains("-V"), "GNU has no -V: {text}");
    }

    #[test]
    fn help_and_version_are_long_only_and_abbreviated() {
        assert_eq!(p(&["--help"]), TsortArgs::Display(Display::Help));
        assert_eq!(p(&["--version"]), TsortArgs::Display(Display::Version));
        assert_eq!(
            p(&["--he"]),
            TsortArgs::Display(Display::Help),
            "glibc matches an abbreviation"
        );
        assert_eq!(p(&["--vers"]), TsortArgs::Display(Display::Version));
        assert_eq!(
            p(&["--help", "--version"]),
            TsortArgs::Display(Display::Help),
            "the first option in the walk wins"
        );
        assert_eq!(
            p(&["--version", "--help"]),
            TsortArgs::Display(Display::Version)
        );
    }

    /// The gvnix text, not GNU's: the first line names the applet and the gvnix version.
    #[test]
    fn version_names_the_applet_and_its_version() {
        assert_eq!(
            version_text().lines().next().unwrap(),
            String::from("tsort (gvnix, GNU coreutils compatible) 9.4")
        );
    }

    /// GNU has no `-h`, `-V` or `-w`; the core's option check refuses them before `parse()`
    /// is reached, which `tests/golden/errors.yaml` pins against GNU.
    #[test]
    fn the_command_declares_only_the_card_s_options() {
        let c = command();
        let longs: Vec<&str> = c.get_arguments().filter_map(|a| a.get_long()).collect();
        assert_eq!(longs, vec!["help", "version"]);
        for a in c.get_arguments() {
            assert!(a.get_short().is_none(), "{} has a short flag", a.get_id());
        }
    }
}
