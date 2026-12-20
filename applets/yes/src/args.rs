use std::ffi::OsString;

use gvnix_applet_api::prelude::*;

/// Argument ids, in GNU's `long_options` order (04 §2: the order ambiguity messages list).
pub mod options {
    pub const STRING: &str = "STRING";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

/// What this invocation prints: one line, over and over, or one of the two texts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum YesArgs {
    /// `--help`/`--version`: glibc's option loop printed and exited there, so no line of
    /// operands exists.
    Display(Display),
    /// The words of the line, in the order they were given. Empty means GNU's default `y`.
    Line(Vec<OsString>),
}

/// Which text `--help`/`--version` asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

impl YesArgs {
    /// The words to print: the operands, or `y` when there were none (spec card §1). Called
    /// once per run, to build the line; it is not in the writing loop.
    pub fn words(&self) -> Vec<OsString> {
        match self {
            YesArgs::Display(_) => Vec::new(),
            YesArgs::Line(w) if w.is_empty() => vec![OsString::from(DEFAULT_WORD)],
            YesArgs::Line(w) => w.clone(),
        }
    }

    /// The line as bytes: the words separated by one space, no newline. The operands are
    /// data, kept as bytes (a non-UTF-8 word prints as itself, §2).
    pub fn line_text(&self) -> Vec<u8> {
        let mut line = Vec::new();
        for (i, w) in self.words().iter().enumerate() {
            if i > 0 {
                line.push(b' ');
            }
            line.extend_from_slice(w.as_encoded_bytes());
        }
        line
    }

    /// The text this invocation prints once, if it is one of the two.
    pub fn display(&self) -> Option<Display> {
        match self {
            YesArgs::Display(d) => Some(*d),
            YesArgs::Line(_) => None,
        }
    }
}

/// GNU's default line when no STRING was given.
const DEFAULT_WORD: &str = "y";

// upstream: src/uu/yes/src/yes.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uu_app`, less
// uucore's localization), with the two rows GNU's own `--help` lists. Adapted: the operand is
// `allow_hyphen_values` — every STRING is data, so `yes -n` reaching clap as an operand would
// be wrong, and it is the core's glibc-shaped option table (04 §2) that reports `yes: invalid
// option -- 'n'` before clap ever sees it.
pub fn command() -> clap::Command {
    clap::Command::new("yes")
        .about("Repeatedly output a line with all specified STRING(s), or 'y'.")
        .override_usage("yes [STRING]...\n  or:  yes OPTION")
        .infer_long_args(true)
        .args_override_self(true)
        .disable_help_flag(true)
        .disable_version_flag(true)
        .arg(
            Arg::new(options::STRING)
                .num_args(0..)
                .action(ArgAction::Append)
                .value_parser(value_parser!(OsString)),
        )
        .arg(
            Arg::new(options::HELP)
                .long("help")
                .help("display this help and exit")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(options::VERSION)
                .long("version")
                .help("output version information and exit")
                .action(ArgAction::SetTrue),
        )
        .after_help(concat!(
            "GNU coreutils online help: <https://www.gnu.org/software/coreutils/>\n",
            "Full documentation at: <https://www.gnu.org/software/coreutils/yes>\n",
            "or available locally via: info '(coreutils) yes invocation'",
        ))
}

/// The text of `yes --help` (stdout, exit 0).
pub fn help_text() -> String {
    command().render_help().to_string()
}

/// The text of `yes --version` (stdout, exit 0). GNU prints its package and copyright; gvnix
/// says who wrote it and which GNU it was written to match.
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Yes as gvnix_applet_api::AppletImpl>::META)
}

// upstream: src/uu/yes/src/yes.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uumain`: GNU's
// `getopt_long` loop, where `--help`/`--version` print and exit and anything else starting
// with `-` is a usage error). Adapted: the loop itself is the core's glibc-shaped option
// table, built from this same `command()` (04 §2), so by the time `parse()` runs the options
// are known good and the only question is which of the three results they leave.
pub fn parse(m: &clap::ArgMatches, _: &ParseCtx) -> Result<YesArgs, UsageError> {
    if m.get_flag(options::HELP) {
        return Ok(YesArgs::Display(Display::Help));
    }
    if m.get_flag(options::VERSION) {
        return Ok(YesArgs::Display(Display::Version));
    }
    Ok(YesArgs::Line(
        m.get_many::<OsString>(options::STRING)
            .unwrap_or_default()
            .cloned()
            .collect(),
    ))
}

/// The matches the core hands `parse()` for these arguments (argv without argv[0]). A test
/// helper for this crate's other modules.
#[cfg(test)]
pub(crate) fn matches_for(argv: &[&str]) -> clap::ArgMatches {
    command()
        .try_get_matches_from(["yes"].iter().chain(argv).map(OsString::from))
        .unwrap_or_else(|e| panic!("{argv:?}: {}", e.render()))
}

/// The `ParseCtx` the core hands `parse()` for the same arguments.
#[cfg(test)]
pub(crate) fn ctx_for(argv: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "yes".into(),
        args: argv.iter().map(OsString::from).collect(),
        ..Default::default()
    }
}

/// The parse of these arguments, panicking on a usage error. For this crate's other modules.
#[cfg(test)]
impl YesArgs {
    pub(crate) fn parse_of(argv: &[&str]) -> YesArgs {
        parse(&matches_for(argv), &ctx_for(argv)).expect("parses")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the core does with these arguments: its glibc-shaped option table (which is
    /// where GNU's option errors come from, 04 §2), then clap, then `parse()`.
    fn parse_of(argv: &[&str]) -> Result<YesArgs, String> {
        let table = gvnix_applet_api::getopt::OptTable::new(&command());
        let args: Vec<OsString> = argv.iter().map(OsString::from).collect();
        let (keep, _) = table.check_end(&args).map_err(|(_, message)| message)?;
        let opts = &args[..keep];
        let m = command()
            .try_get_matches_from(std::iter::once(OsString::from("yes")).chain(opts.to_vec()))
            .map_err(|e| e.render().to_string())?;
        let ctx = ParseCtx {
            prog: "yes".into(),
            args: opts.to_vec(),
            ..Default::default()
        };
        parse(&m, &ctx).map_err(|e| e.message)
    }

    fn words(argv: &[&str]) -> Vec<String> {
        match parse_of(argv) {
            Ok(YesArgs::Line(_)) => parse_of(argv)
                .expect("parses")
                .words()
                .iter()
                .map(|w| w.to_string_lossy().into_owned())
                .collect(),
            Ok(YesArgs::Display(d)) => panic!("not a line: {d:?}"),
            Err(e) => panic!("usage error: {e}"),
        }
    }

    fn err(argv: &[&str]) -> String {
        parse_of(argv).expect_err("a usage error")
    }

    /// Spec card §1: the default `y`, and the words joined by one space in the order given.
    #[test]
    fn the_operands_are_the_words_of_the_line() {
        assert_eq!(words(&[]), vec!["y"]);
        assert_eq!(words(&["a", "b"]), vec!["a", "b"]);
        assert_eq!(words(&["b", "a"]), vec!["b", "a"]);
        // `yes ''` prints empty lines: one operand, no bytes of its own.
        assert_eq!(words(&[""]), vec![""]);
        assert_eq!(
            YesArgs::parse_of(&[""]).line_text(),
            Vec::<u8>::new(),
            "an empty operand prints an empty line"
        );
        assert_eq!(YesArgs::parse_of(&[]).line_text(), b"y".to_vec());
        assert_eq!(YesArgs::parse_of(&["a", "b"]).line_text(), b"a b".to_vec());
    }

    /// Pitfall 2, and §2: `--` ends option processing, and what follows it is data — a
    /// leading dash, a second `--`, even a word that spells an option.
    #[test]
    fn a_double_dash_makes_data_of_what_follows() {
        assert_eq!(words(&["--", "-n"]), vec!["-n"]);
        assert_eq!(words(&["--", "--help"]), vec!["--help"]);
        assert_eq!(words(&["--", "--version"]), vec!["--version"]);
        assert_eq!(words(&["--", "--"]), vec!["--"]);
        assert_eq!(words(&["--", "--", "x"]), vec!["--", "x"]);
        assert_eq!(words(&["--", "--he"]), vec!["--he"]);
        assert_eq!(words(&["-"]), vec!["-"], "a lone dash is an operand");
        // The operands before and after the marker are one line, in order (§1).
        assert_eq!(words(&["a", "--", "b"]), vec!["a", "b"]);
        assert_eq!(words(&["x", "--", "-y"]), vec!["x", "-y"]);
        assert_eq!(words(&["--"]), vec!["y"], "`yes --` prints the default");
    }

    /// A `--help`/`--version` ends option processing where it stands (glibc), so it wins
    /// over an option error after it and over operands anywhere. An unambiguous abbreviation
    /// of either is that option (`--he`, `--v`), as `getopt_long` resolves it.
    #[test]
    fn help_and_version_end_the_option_loop() {
        for (a, d) in [
            (vec!["--help"], Display::Help),
            (vec!["--h"], Display::Help),
            (vec!["--he"], Display::Help),
            (vec!["--help", "--help"], Display::Help),
            (vec!["--help", "--bogus"], Display::Help),
            (vec!["--he", "--bogus"], Display::Help),
            (vec!["--help", "x"], Display::Help),
            (vec!["x", "--help"], Display::Help),
            (vec!["x", "--help", "--bogus"], Display::Help),
            (vec!["--version"], Display::Version),
            (vec!["--v"], Display::Version),
            (vec!["--ver"], Display::Version),
            (vec!["--version", "--x"], Display::Version),
            (vec!["x", "--version"], Display::Version),
        ] {
            assert_eq!(parse_of(&a).expect("parses").display(), Some(d), "{a:?}");
        }
    }

    /// Pitfall 2 and §2: an option that is not `--help`/`--version` is a usage error, with
    /// glibc's words; `-n` is not `echo`'s `-n`. The core's table reports these before
    /// `parse()` runs, which is what `parse_of` above mirrors.
    #[test]
    fn any_other_option_is_a_usage_error() {
        assert_eq!(err(&["--bogus"]), "unrecognized option '--bogus'");
        assert_eq!(err(&["--x"]), "unrecognized option '--x'");
        assert_eq!(err(&["-n"]), "invalid option -- 'n'");
        assert_eq!(err(&["-h"]), "invalid option -- 'h'");
        assert_eq!(err(&["-help"]), "invalid option -- 'h'");
        assert_eq!(err(&["-5"]), "invalid option -- '5'");
        assert_eq!(err(&["a", "-n"]), "invalid option -- 'n'");
        assert_eq!(
            err(&["--help=x"]),
            "option '--help' doesn't allow an argument"
        );
        assert_eq!(
            err(&["--version=y"]),
            "option '--version' doesn't allow an argument"
        );
    }

    /// The line is bytes, not text: a word that is not valid UTF-8 prints as itself (§2).
    #[test]
    fn a_word_may_be_any_bytes() {
        use std::os::unix::ffi::OsStringExt as _;
        let raw = OsString::from_vec(b"a\xff\xffb".to_vec());
        let m = command()
            .try_get_matches_from([OsString::from("yes"), raw])
            .expect("parses");
        let a = parse(&m, &ParseCtx::default()).expect("parse");
        assert_eq!(a.line_text(), b"a\xff\xffb".to_vec());
    }
}
