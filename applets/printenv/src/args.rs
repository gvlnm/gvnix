use gvnix_applet_api::prelude::*;

/// The long option ids and the operand (04 §2: the core checks argv against this table the
/// way glibc `getopt_long` would, so every message of spec card §3 — `invalid option -- 'Z'`,
/// `unrecognized option '--bogus'`, `option '--=x' is ambiguous; possibilities: '--null'
/// '--help' '--version'` — is the core's, and no code here repeats it).
///
/// The three options are in GNU's `long_options` order (`printenv.c:183-187`), because that is
/// the order an ambiguity message lists them in.
const NULL: &str = "null";
const HELP: &str = "help";
const VERSION: &str = "version";
const VARIABLES: &str = "variables";

/// Which text this invocation prints instead of the environment. `--help` and `--version` are
/// options whose effect is to print and exit (`printenv.c:214-219`: `usage (EXIT_SUCCESS)`
/// and `version (); exit (EXIT_SUCCESS)`), not actions on the environment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// Validated arguments. `parse` accepts only the shapes of spec card §2 and fails the rest
/// with a `UsageError` that carries GNU's text; the core turns that into
/// `printenv: <text>` plus the `Try 'printenv --help'` line and `USAGE_EXIT`.
///
/// `names` are the operands, in the order they were given and with repeats: `printenv HOME
/// HOME` prints the value twice (`printenv.c:102-127` walks `argv[optind - 1]` forward). They
/// are `OsString` because a variable name is a byte string, not text (spec card §7 pitfall 3).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PrintenvArgs {
    /// `-0`, `--null`: end each output line with NUL instead of newline.
    pub null: bool,
    /// The `VARIABLE` operands, in order, repeats included. Empty means *print them all*
    /// (`printenv.c:87-97`), which is a different program path, not a loop over nothing.
    pub names: Vec<OsString>,
    /// `--help` or `--version`, if one was given. GNU reads them inside its option loop and
    /// exits there, so the first one it reaches wins and nothing after it is looked at; the
    /// core truncates the arguments at that option for us (04 §2).
    pub display: Option<Display>,
}

impl PrintenvArgs {
    /// The byte that ends one printed entry: NUL under `-0`, LF otherwise. GNU keeps one
    /// `line_ending` for the whole run (`printenv.c:200`) — the flag changes the ending and
    /// nothing else, not even when a value already holds a newline.
    pub fn separator(&self) -> u8 {
        if self.null { b'\0' } else { b'\n' }
    }

    /// Whether the operands named the variables to print (`false`: print them all).
    pub fn named(&self) -> bool {
        !self.names.is_empty()
    }
}

/// The CLI (spec card §2). Long options in GNU's `long_options` order (04 §2).
///
/// clap's automatic `--help`/`--version` are disabled: GNU's `getopt_long` optstring is
/// `"+o:0"` and has no `h` or `V`, so `-h` and `-V` are *invalid options*, exit 2 (measured:
/// `printenv -h` → `invalid option -- 'h'`, `printenv -V` → `invalid option -- 'V'`). Declared
/// as `SetTrue` flags with the ids `help`/`version`, they end option processing the way
/// glibc's caller exits there (04 §2) and `run()` prints the text.
///
/// GNU's `+` optstring means option parsing stops at the first operand: `printenv HOME --null`
/// prints `HOME`'s value and exits 1, because `--null` is a variable name there (measured;
/// likewise `HOME --help`, `HOME --version`, `HOME -0`, `HOME --`). `trailing_var_arg(true)`
/// and no `allow_hyphen_values` on the operand is how 04 §2 spells that, and the core then
/// validates the options up to the first operand with real glibc semantics — which also gives
/// the empty operand (`printenv ""`) and `NAME=value` (`printenv A=B`) their GNU meaning: they
/// are variable names that no environment holds.
pub fn command() -> clap::Command {
    Command::new("printenv")
        .about("Print the values of certain environment variables.")
        .override_usage("printenv [OPTION]... [VARIABLE]...")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .args_override_self(true)
        .args_conflicts_with_subcommands(true)
        // GNU's getopt_long abbreviates a long option by any unambiguous prefix (measured:
        // `printenv --n HOME` prints HOME's value; `--n=x` is the ambiguous case, and the
        // possibilities it lists are `--null`, `--help`, `--version`, in `long_options` order).
        .infer_long_args(true)
        .trailing_var_arg(true)
        .arg(
            Arg::new(NULL)
                .short('0')
                .long("null")
                .action(ArgAction::SetTrue)
                .help("end each output line with NUL, not newline"),
        )
        .arg(
            Arg::new(HELP)
                .long("help")
                .action(ArgAction::SetTrue)
                .help("display this help and exit"),
        )
        .arg(
            Arg::new(VERSION)
                .long("version")
                .action(ArgAction::SetTrue)
                .help("output version information and exit"),
        )
        .arg(
            Arg::new(VARIABLES)
                .action(ArgAction::Append)
                .num_args(0..)
                .value_parser(value_parser!(OsString))
                .trailing_var_arg(true)
                .help("VARIABLE"),
        )
        // GNU's own prose after the option table (`printenv --help` of coreutils 9.4).
        .after_help(
            "If no VARIABLE is specified, print variable name and value pairs.\n\n\
             Exit status:\n\
             \x20 1  if a VARIABLE is not found in the environment",
        )
}

/// clap matches → typed arguments (spec card §2, §3). Every usage error of the card is either
/// the core's option check (04 §2) or an impossible path here: `printenv` takes no option
/// value to validate, no operand count to bound (`0..`), and no conflicting pair. `--help`
/// and `--version` are handled in the order GNU's loop meets them.
pub fn parse(m: &ArgMatches, _: &ParseCtx) -> Result<PrintenvArgs, UsageError> {
    Ok(PrintenvArgs {
        null: m.get_flag(NULL),
        names: m
            .get_many::<OsString>(VARIABLES)
            .into_iter()
            .flatten()
            .cloned()
            .collect(),
        // `printenv.c` exits at the first of them, so a later one is never read; the core has
        // already cut the arguments there.
        display: if m.get_flag(HELP) {
            Some(Display::Help)
        } else if m.get_flag(VERSION) {
            Some(Display::Version)
        } else {
            None
        },
    })
}

/// The text of `--help` (stdout, exit 0): gvnix renders it from `command()`, as every applet
/// here does — the house deviation from "GNU's texts" of spec card §2, recorded in NOTES.md.
/// G11 asks that every in-scope option be listed; the words of each line are GNU's.
pub fn help_text() -> String {
    let mut t = command().render_help().to_string();
    if !t.ends_with('\n') {
        t.push('\n');
    }
    t
}

/// The text of `--version` (stdout, exit 0): the `NAME (gvnix VERSION)` banner of the other
/// applets (`echo`, `dirname`, `uname`, `env`), not GNU's package lines (NOTES.md).
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Printenv as gvnix_applet_api::AppletImpl>::META)
}

/// clap's matches for `args` — the argument half of what the core does before `parse` (04 §2).
/// The GNU wording of a bad option is the core's, so no test here asks for it; `run.rs` and
/// `lib.rs` check those exit codes end to end, through the real chain.
#[cfg(test)]
pub(crate) fn matches_for(args: &[&str]) -> ArgMatches {
    let argv: Vec<OsString> = std::iter::once("printenv".into())
        .chain(args.iter().map(OsString::from))
        .collect();
    command()
        .try_get_matches_from(&argv)
        .unwrap_or_else(|e| panic!("clap must accept {args:?}: {e}"))
}

/// The session of a test run: a program called `printenv`, nothing else.
#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    let _ = args;
    ParseCtx {
        prog: "printenv".into(),
        ..Default::default()
    }
}

/// The arguments of `argv`, for the sibling modules' tests: they check their own logic against
/// the real parse rather than a hand-built `PrintenvArgs` (08 §4 step 9).
#[cfg(test)]
pub(crate) fn parse_of(argv: &[&str]) -> PrintenvArgs {
    parse(&matches_for(argv), &ctx_for(argv)).expect("parse")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> PrintenvArgs {
        parse_of(args)
    }

    /// G3 item 1: each in-scope option, in each spelling the card's Syntax gives, and the
    /// operands.
    #[test]
    fn each_option_parses_to_its_field() {
        assert_eq!(p(&[]), PrintenvArgs::default(), "no option, no operand");
        assert!(p(&["-0"]).null, "-0");
        assert!(p(&["--null"]).null, "--null");
        // GNU's unambiguous long-option abbreviations (measured: `--n`, `--nu`, `--nul`).
        for a in ["--n", "--nu", "--nul"] {
            assert!(p(&[a]).null, "{a}");
        }
        assert!(!p(&["--null"]).names.iter().any(|n| n == "null"));
        assert_eq!(
            p(&["--help"]).display,
            Some(Display::Help),
            "long help only, with its own id"
        );
        assert_eq!(
            p(&["--version"]).display,
            Some(Display::Version),
            "long version only"
        );
        assert_eq!(p(&["--vers"]).display, Some(Display::Version), "--vers");
    }

    /// §1: the operands are the variables to print, in order, repeats included — they are
    /// data, and a name is never looked at as an option once an operand has been seen.
    #[test]
    fn operands_are_variable_names_in_order() {
        let names = |a: &[&str]| -> Vec<String> {
            p(a).names
                .iter()
                .map(|s| s.to_string_lossy().into_owned())
                .collect()
        };
        assert_eq!(names(&["HOME"]), ["HOME"]);
        assert_eq!(names(&["HOME", "HOME"]), ["HOME", "HOME"], "repeats stay");
        assert_eq!(names(&["A", "B", "C"]), ["A", "B", "C"], "order stays");
        assert_eq!(names(&["-0", "HOME"]), ["HOME"], "with a flag first");
        assert_eq!(names(&["--null", "HOME"]), ["HOME"]);
        assert_eq!(names(&["--", "HOME"]), ["HOME"], "after a marker");
        // §7 pitfall 2: `-`, `--`, `NAME=value` and the empty operand are names, not options.
        assert_eq!(names(&["-"]), ["-"]);
        assert_eq!(names(&["A=B"]), ["A=B"]);
        assert_eq!(names(&["a=b=c"]), ["a=b=c"]);
        assert_eq!(names(&[""]), [""], "the empty operand is a name");
        assert_eq!(names(&["-0", "-"]), ["-"], "and after a flag");
    }

    /// GNU's `+` optstring: after the first operand everything is an operand (measured:
    /// `printenv HOME --null` prints HOME's value and exits 1).
    #[test]
    fn an_option_after_an_operand_is_a_name() {
        for opt in ["--null", "--help", "--version", "-0", "--"] {
            let a = p(&["HOME", opt]);
            assert_eq!(
                a.names,
                vec![OsString::from("HOME"), OsString::from(opt)],
                "{opt} after an operand"
            );
            assert!(!a.null, "{opt} after an operand");
            assert_eq!(a.display, None, "{opt} after an operand");
        }
        // the flag before the operand still applies to the whole run
        let a = p(&["-0", "HOME", "--null"]);
        assert!(a.null);
        assert_eq!(a.names, vec!["HOME", "--null"]);
    }

    /// A repeated flag is not an error and changes nothing (GNU's loop just sets it again).
    #[test]
    fn a_repeated_option_is_harmless() {
        assert!(p(&["-0", "-0"]).null);
        assert!(p(&["--null", "--null"]).null);
        assert_eq!(p(&["-0", "-0"]).names, Vec::<OsString>::new());
    }

    /// The two derived helpers of §1/§2.
    #[test]
    fn the_separator_and_the_mode_follow_the_arguments() {
        assert_eq!(p(&[]).separator(), b'\n');
        assert_eq!(p(&["-0"]).separator(), b'\0');
        assert_eq!(p(&["--null"]).separator(), b'\0');
        assert!(!p(&[]).named(), "no operand: print them all");
        assert!(p(&["HOME"]).named());
        assert!(p(&[""]).named(), "even the empty name is an operand");
    }

    /// `-h` and `-V` are not options of this command: GNU's optstring has no `h` and no `V`
    /// (measured: both are invalid options, exit 2 — the core's message, `run.rs`'s exit code).
    #[test]
    fn there_is_no_short_help_or_version() {
        for a in ["-h", "-V"] {
            assert!(
                command().try_get_matches_from(["printenv", a]).is_err(),
                "{a} must not parse as an option"
            );
        }
    }

    /// §2, G11: `--help` lists every in-scope option, in GNU's words, with the card's syntax
    /// line. The text is rendered from `command()`, so the table and the help cannot drift.
    #[test]
    fn the_help_text_lists_every_in_scope_option() {
        let h = help_text();
        assert!(
            h.contains("Usage: printenv [OPTION]... [VARIABLE]..."),
            "{h}"
        );
        assert!(h.contains("-0"), "`-0`: {h}");
        assert!(h.contains("--null"), "--null: {h}");
        assert!(h.contains("NUL"), "the meaning of -0: {h}");
        assert!(h.contains("--help"), "--help: {h}");
        assert!(h.contains("--version"), "--version: {h}");
        assert!(h.contains("VARIABLE"), "the operand: {h}");
        assert!(h.contains("If no VARIABLE is specified"), "{h}");
        assert!(h.ends_with('\n'), "{h}");
    }

    /// §2: `--version` is gvnix's banner for this applet (NOTES.md, "The help and version
    /// texts are gvnix's").
    #[test]
    fn the_version_text_names_the_applet_and_version() {
        let v = version_text();
        assert_eq!(
            v.lines().next().unwrap(),
            String::from("printenv (gvnix, GNU coreutils compatible) 9.4")
        );
        assert!(v.contains("Tested against GNU coreutils 9.4"), "{v}");
    }

    /// §9: `printenv` never changes the environment, so the parse holds no assignment and no
    /// command to run: an operand with `=` is only ever a name to look up.
    #[test]
    fn an_assignment_is_a_name_and_nothing_else() {
        for a in ["A=B", "HOME=x", "=", "x=", "a=b=c"] {
            let got = p(&[a]);
            assert_eq!(got.names, vec![OsString::from(a)], "{a}");
            assert_eq!(got.display, None, "{a}");
            assert!(!got.null, "{a}");
        }
    }
}
