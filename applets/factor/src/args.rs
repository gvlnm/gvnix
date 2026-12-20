use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2): `NUMBER…` operands, `-h`/`--exponents`, and
// `--help`/`--version`. `command()` starts from upstream `uu_app()`
// (`src/uu/factor/src/factor.rs@dc1efd8`), keeping its ids and names, its
// `infer_long_args(true)` (glibc's `getopt_long` matches an abbreviation: `--exp` and
// `--e` are `--exponents`), and its `Append` NUMBER operand; the `-h` short flag GNU has
// and clap's automatic `-h`/`-V` are reconciled with GNU 9.4's texts. A leading `-` is
// getopt's business, not clap's: the core's option check refuses `factor -12` with
// `invalid option -- '1'` before `parse()` is reached (pitfall 5), and `factor -- -12`
// reaches `parse()` as an operand and is refused by `upstream::parse_num`.

/// What a `--help`/`--version` option asks for. glibc handles both inside the option loop
/// and exits, so nothing after them is looked at: `factor 8 --help` prints the help, because
/// glibc permutes the operand after the options and the loop ends first (pitfall 5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// A run: the operands and the `-h` flag. An empty operand list means "read standard
/// input" (pitfall 6); the operands are numbers, never paths, so nothing here is opened.
#[derive(Clone, Debug, PartialEq)]
pub struct Invocation {
    pub operands: Vec<OsString>,
    pub exponents: bool,
}

/// The arguments of one invocation.
#[derive(Clone, Debug, PartialEq)]
pub enum FactorArgs {
    /// `--help` or `--version`: print and exit 0 (glibc does this inside the option loop).
    Display(Display),
    Run(Invocation),
}

// upstream: src/uu/factor/src/factor.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`mod
// options`) — the same ids and names.
mod options {
    pub const NUMBER: &str = "number";
    pub const EXPONENTS: &str = "exponents";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

// upstream: src/uu/factor/src/factor.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uu_app`).
// Kept: the ids, the long names, `infer_long_args(true)`, the `Append` NUMBER operand, the
// `-h`/`--exponents` flag. Changed: GNU 9.4's English texts instead of `uucore::translate!`,
// GNU's usage line (`Usage: factor [OPTION] [NUMBER]...`), and `--help`/`--version` as
// long-only flags the core's option loop answers (upstream has a `--version` flag too, but
// no `--help` of its own — clap's automatic one is disabled here, as in `tsort`).
pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("factor")
        .about(
            "Print the prime factors of each specified integer NUMBER.  If none\n\
             are specified on the command line, read them from standard input.",
        )
        .override_usage("factor [OPTION] [NUMBER]...")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .args_override_self(true)
        .infer_long_args(true)
        .arg(
            Arg::new(NUMBER)
                .action(ArgAction::Append)
                .value_name("NUMBER")
                .help("number to factorize; standard input is read when none is given")
                .value_parser(value_parser!(OsString)),
        )
        .arg(
            Arg::new(EXPONENTS)
                .short('h')
                .long(EXPONENTS)
                .action(ArgAction::SetTrue)
                .help("print repeated factors in form p^e unless e is 1"),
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

/// The text of `factor --help` (stdout, exit 0): clap's rendering of the definition above,
/// which carries every in-scope option (G11).
pub fn help_text() -> String {
    command().render_help().to_string()
}

/// The text of `factor --version` (stdout, exit 0). GNU prints its package and copyright;
/// gvnix names itself from the core, as `uname`, `sleep` and `dirname` do.
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Factor as gvnix_applet_api::AppletImpl>::META)
}

// upstream: src/uu/factor/src/factor.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uumain`'s
// option read), with glibc's walk order: `--help`/`--version` are answered inside the option
// loop, at the first one met, before any operand is looked at.
pub fn parse(m: &clap::ArgMatches, c: &ParseCtx) -> Result<FactorArgs, UsageError> {
    use options::*;
    // `ParseCtx::args` is the argv the core walked up to and including that option (04 §2,
    // api-0.4), which is the order GNU saw; the flags say which were *given*, not which came
    // first, and are only the fallback for a caller that hands matches with no argv behind
    // them (as `tsort`'s parse does the same).
    let display = first_display(&c.args)
        .or_else(|| m.get_flag(HELP).then_some(Display::Help))
        .or_else(|| m.get_flag(VERSION).then_some(Display::Version));
    if let Some(d) = display {
        return Ok(FactorArgs::Display(d));
    }
    Ok(FactorArgs::Run(Invocation {
        operands: m
            .get_many::<OsString>(NUMBER)
            .into_iter()
            .flatten()
            .cloned()
            .collect(),
        exponents: m.get_flag(EXPONENTS),
    }))
}

/// The first `--help`/`--version` in the arguments, the way glibc's option loop meets them:
/// an abbreviation of a long option name is that option (`--exp`, `--e`, `--he`;
/// `infer_long_args`), a `--` ends the options, and a single `-` is an operand, not an
/// option.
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
        prog: "factor".into(),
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
        .try_get_matches_from(std::iter::once("factor").chain(args.iter().copied()))
        .expect("args")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> FactorArgs {
        parse(&matches_for(args), &ctx_for(args)).expect("parse")
    }

    fn run(args: &[&str]) -> Invocation {
        match p(args) {
            FactorArgs::Run(i) => i,
            other => panic!("{args:?}: {other:?}"),
        }
    }

    #[test]
    fn no_arguments_read_the_stage_input() {
        assert_eq!(run(&[]).operands, Vec::<OsString>::new());
        assert!(!run(&[]).exponents);
        assert_eq!(p(&[]), p(&["--"]));
    }

    /// Pitfall 5: GNU permutes — an option after an operand is still an option, so
    /// `factor 8 -h` is `8: 2^3`.
    #[test]
    fn options_are_read_after_an_operand() {
        assert!(run(&["8", "-h"]).exponents);
        assert!(run(&["-h", "8"]).exponents);
        assert!(run(&["8", "--exponents"]).exponents);
        assert_eq!(run(&["8", "-h"]).operands, vec![OsString::from("8")]);
    }

    /// Pitfall 5: `--exp` and `--e` are unambiguous prefixes of `--exponents`
    /// (`infer_long_args`), and `-hh` is two `-h`s.
    #[test]
    fn abbreviations_and_repeats() {
        assert!(run(&["--exp", "12"]).exponents);
        assert!(run(&["--e", "12"]).exponents);
        assert!(run(&["-hh", "12"]).exponents);
    }

    #[test]
    fn operands_are_numbers_of_any_shape() {
        // after `--` everything is data, a flag or not
        assert_eq!(
            run(&["--", "-h"]).operands,
            vec![OsString::from("-h")],
            "after --, -h is an operand, not the flag"
        );
        assert_eq!(
            run(&["--", "--help"]).operands,
            vec![OsString::from("--help")]
        );
        assert_eq!(
            run(&["12", "1", "0", "2", "97"]).operands.len(),
            5,
            "every operand is kept, in order"
        );
    }

    /// An operand that is not UTF-8 is kept as bytes: factor names it with escapes (pitfall
    /// 4). `\xff` cannot be spelled in a `&str` literal (0xff is not a valid UTF-8 scalar),
    /// so the bytes go in through `OsString::from_vec` — which is what the core's argv is.
    #[test]
    fn invalid_byte_operands_survive_to_parse_num() {
        use std::os::unix::ffi::OsStringExt;
        let op = OsString::from_vec(vec![b'\xff']);
        let m = command()
            .try_get_matches_from(std::iter::once(OsString::from("factor")).chain([op.clone()]))
            .expect("matches");
        let c = ParseCtx {
            prog: "factor".into(),
            args: vec![op],
            ..Default::default()
        };
        match parse(&m, &c).expect("parse") {
            FactorArgs::Run(i) => assert_eq!(
                i.operands,
                vec![OsString::from_vec(vec![b'\xff'])],
                "invalid bytes survive to parse_num"
            ),
            other => panic!("{other:?}"),
        }
    }

    /// glibc handles `--help`/`--version` inside the option loop, where it reads the
    /// arguments left to right and exits at the first one it meets: `factor --help --version`
    /// is the help, `--version --help` the version.
    #[test]
    fn help_and_version_are_long_only_and_abbreviated() {
        assert_eq!(p(&["--help"]), FactorArgs::Display(Display::Help));
        assert_eq!(p(&["--version"]), FactorArgs::Display(Display::Version));
        assert_eq!(
            p(&["--he"]),
            FactorArgs::Display(Display::Help),
            "glibc matches an abbreviation"
        );
        assert_eq!(
            p(&["8", "--help"]),
            FactorArgs::Display(Display::Help),
            "GNU answers --help, not the operand (pitfall 5)"
        );
        assert_eq!(
            p(&["--help", "--version"]),
            FactorArgs::Display(Display::Help),
            "the first option in the walk wins"
        );
        assert_eq!(
            p(&["--version", "--help"]),
            FactorArgs::Display(Display::Version)
        );
        // after `--`, both are operands
        assert_eq!(
            run(&["--", "--help"]).operands,
            vec![OsString::from("--help")]
        );
    }

    /// G11: the help names every in-scope option, on GNU's usage line, and does not invent
    /// a short flag GNU does not have.
    #[test]
    fn the_help_lists_what_the_card_puts_in_scope() {
        let text = help_text();
        assert!(
            text.contains("Usage: factor [OPTION] [NUMBER]..."),
            "{text}"
        );
        assert!(text.contains("-h, --exponents"), "{text}");
        assert!(text.contains("--help"), "{text}");
        assert!(text.contains("--version"), "{text}");
        assert!(
            text.contains("Print the prime factors of each specified integer NUMBER"),
            "{text}"
        );
        assert!(!text.contains("-V"), "GNU has no -V: {text}");
    }

    /// The core's gvnix text, not GNU's (api-0.137): the first line keeps GNU's shape and
    /// names the reference's version.
    #[test]
    fn version_names_the_applet_and_its_version() {
        assert_eq!(
            version_text().lines().next().unwrap(),
            "factor (gvnix, GNU coreutils compatible) 9.4"
        );
    }

    /// The command declares only the card's options (§2): `-h`/`--exponents`, the NUMBER
    /// operand, and the two long display flags. GNU has no `-V`; the core's option check
    /// refuses it before `parse()` is reached, which `tests/golden/errors.yaml` pins
    /// against GNU.
    #[test]
    fn the_command_declares_only_the_cards_options() {
        let c = command();
        let longs: Vec<&str> = c.get_arguments().filter_map(|a| a.get_long()).collect();
        assert_eq!(longs, vec!["exponents", "help", "version"]);
        let shorts: Vec<char> = c.get_arguments().filter_map(|a| a.get_short()).collect();
        assert_eq!(shorts, vec!['h']);
    }
}
