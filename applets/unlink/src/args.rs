use gvnix_applet_api::prelude::*;

// In-scope options (spec card §2):
//   FILE                — exactly one operand
//   --help, --version   — GNU's texts (rendered by gvnix from `command()`; NOTES.md)
//
// GNU's `unlink.c` has no short options: its optstring is empty, so `-h`, `-V` and every
// other letter is `invalid option -- 'x'`, exit 1 (measured: `unlink -h`, `unlink -V`).
// The two long options are declared as `SetTrue` flags with their own ids and clap's
// automatic `--help`/`--version` are disabled, so `-h`/`-V` stay invalid options exactly
// as GNU's, and the core checks argv against this table the way glibc `getopt_long`
// would (04 §2): `--bogus` says `unrecognized option '--bogus'` and `--he` is an
// unambiguous abbreviation of `--help`, without any code here repeating the wording.
//
// GNU's getopt permutes (no `+` optstring): `unlink f --` removes `f`, and `unlink f g`
// is `extra operand ‘g’` (GNU's `quote`, locale style) + the Try line, exit 1.
const HELP: &str = "help";
const VERSION: &str = "version";
const FILE: &str = "file";

/// Which text this invocation prints instead of removing anything. `--help` and
/// `--version` are options whose effect is to print and exit, not actions on a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// Validated arguments. `parse` accepts only the one shape of spec card §2 — exactly one
/// `FILE` operand — and fails the rest with a `UsageError` that carries GNU's text; the
/// core turns that into `unlink: <text>` plus the `Try 'unlink --help'` line and
/// `USAGE_EXIT` (1, measured for every usage error of this command).
///
/// `operands` has exactly one entry on the run path: GNU 9.4's `unlink.c` takes
/// `argv[optind]` and refuses a second operand before touching the file system.
#[derive(Clone, Debug)]
pub struct UnlinkArgs {
    /// The one `FILE` operand. `OsString` because a file name is a byte string.
    pub operands: Vec<OsString>,
    /// `--help` or `--version`, if one was given. GNU reads them inside its option loop
    /// and exits there, so the first one it reaches wins and nothing after it is looked
    /// at; the core truncates the arguments at that option (04 §2).
    pub display: Option<Display>,
}

/// The CLI (spec card §2). Long options in GNU's `long_options` order (`--help`,
/// `--version`).
pub fn command() -> clap::Command {
    Command::new("unlink")
        // GNU's about line, verbatim (measured: `unlink --help`).
        .about("Call the unlink function to remove the specified FILE.")
        .override_usage("unlink FILE")
        .disable_help_flag(true)
        .disable_version_flag(true)
        // glibc's `getopt_long` resolves an abbreviation of a long name that is
        // unambiguous (measured: `unlink --he` prints the help); `--h` is the only
        // ambiguity-free prefix shared by the two names' first letters, so both `--h`,
        // `--he` and `--v` resolve.
        .infer_long_args(true)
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
        // The one operand, hidden: GNU's `unlink --help` lists no `Arguments:` section,
        // so the help must not say `[file]...  FILE` as if several files were allowed
        // (`nproc`, `uname`, `dirname`, `hostid` hide theirs the same way).
        .arg(
            Arg::new(FILE)
                .hide(true)
                .num_args(0..)
                .value_parser(value_parser!(OsString)),
        )
}

/// clap matches → typed arguments (spec card §2). The operand count is the whole check:
/// GNU 9.4's `unlink.c`, after its option loop,
///
/// ```c
/// if (optind >= argc)
///   {
///     error (0, 0, _("missing operand"));
///     usage (EXIT_FAILURE);
///   }
/// if (optind + 1 < argc)
///   {
///     error (0, 0, _("extra operand %s"), quote (argv[optind + 1]));
///     usage (EXIT_FAILURE);
///   }
/// ```
///
/// (`unlink --` alone is the missing-operand case: `--` names no operand — pitfall 1.)
/// The extra operand is quoted GNU's `quote`: `‘b’` in a UTF-8 locale (measured).
pub fn parse(m: &ArgMatches, _: &ParseCtx) -> Result<UnlinkArgs, UsageError> {
    let display = if m.get_flag(HELP) {
        Some(Display::Help)
    } else if m.get_flag(VERSION) {
        Some(Display::Version)
    } else {
        None
    };
    let operands: Vec<OsString> = m
        .get_many::<OsString>(FILE)
        .into_iter()
        .flatten()
        .cloned()
        .collect();
    if let Some(display) = display {
        // GNU answers `--help`/`--version` inside its option loop, before the operand
        // check: `unlink --help` is the help text even with no operand (measured).
        return Ok(UnlinkArgs {
            operands,
            display: Some(display),
        });
    }
    if operands.is_empty() {
        return Err(UsageError::new("missing operand"));
    }
    if let Some(extra) = operands.get(1) {
        return Err(UsageError::new(format!(
            "extra operand {}",
            quote_name(extra, QuoteStyle::Locale)
        )));
    }
    Ok(UnlinkArgs {
        operands,
        display: None,
    })
}

/// The text of `--help` (stdout, exit 0): gvnix renders it from `command()`, as every
/// applet here does — the house deviation from "GNU's texts" of spec card §2, recorded
/// in NOTES.md. G11 asks that every in-scope option be listed; the words of each line
/// are GNU's.
pub fn help_text() -> String {
    let mut t = command().render_help().to_string();
    if !t.ends_with('\n') {
        t.push('\n');
    }
    t
}

/// The text of `--version` (stdout, exit 0): the `NAME (gvnix VERSION)` banner of the
/// other applets (`printenv`, `uname`, `env`), not GNU's package lines (NOTES.md).
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Unlink as gvnix_applet_api::AppletImpl>::META)
}

#[cfg(test)]
pub(crate) fn p(args: &[&str]) -> UnlinkArgs {
    let argv: Vec<OsString> = std::iter::once("unlink".into())
        .chain(args.iter().map(OsString::from))
        .collect();
    let m = command()
        .try_get_matches_from(&argv)
        .unwrap_or_else(|e| panic!("clap must accept {args:?}: {e}"));
    parse(&m, &ParseCtx::default()).expect("parse")
}

#[cfg(test)]
pub(crate) fn err(args: &[&str]) -> UsageError {
    let argv: Vec<OsString> = std::iter::once("unlink".into())
        .chain(args.iter().map(OsString::from))
        .collect();
    let m = command().try_get_matches_from(&argv);
    match m {
        Ok(m) => parse(&m, &ParseCtx::default()).expect_err("parse must fail"),
        Err(e) => panic!("clap must not reject {args:?}: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// G3 item 1: the one in-scope operand, and the two long options.
    #[test]
    fn the_operand_and_the_two_long_options_parse() {
        let a = p(&["f"]);
        assert_eq!(a.operands, vec![OsString::from("f")]);
        assert_eq!(a.display, None);
        assert_eq!(p(&["--help"]).display, Some(Display::Help));
        assert_eq!(p(&["--version"]).display, Some(Display::Version));
        assert!(
            p(&["--help"]).operands.is_empty(),
            "--help needs no operand"
        );
        // unambiguous abbreviations (measured: `unlink --he` prints the help)
        assert_eq!(p(&["--hel"]).display, Some(Display::Help));
        assert_eq!(p(&["--vers"]).display, Some(Display::Version));
        // `--` names no operand but ends option parsing: `unlink -- f` removes `f`
        assert_eq!(p(&["--", "f"]).operands, vec![OsString::from("f")]);
        // GNU's getopt permutes: the operand may come after `--`
        assert_eq!(p(&["f", "--"]).operands, vec![OsString::from("f")]);
        // and a name is bytes, not text: any operand, `-` included, is a FILE
        assert_eq!(p(&["-"]).operands, vec![OsString::from("-")]);
    }

    /// G3 item 1: the operand count is the whole check, with GNU's wording (pitfalls 1-2,
    /// measured with the reference).
    #[test]
    fn the_operand_count_is_checked_with_gnus_words() {
        // pitfall 1: no operand, and `unlink --` alone
        let cases: &[&[&str]] = &[&[], &["--"]];
        for args in cases {
            let e = err(args);
            assert_eq!(e.message, "missing operand", "{args:?}");
            assert!(e.hint, "{args:?}: the Try line follows");
            assert_eq!(e.code, None, "USAGE_EXIT (1) is the default");
        }
        // pitfall 2: two operands name the second, quoted GNU's `quote` way
        let e = err(&["a", "b"]);
        assert_eq!(e.message, "extra operand \u{2018}b\u{2019}");
        assert!(e.hint);
        let e = err(&["a", "b", "c"]);
        assert_eq!(
            e.message, "extra operand \u{2018}b\u{2019}",
            "only the second is named"
        );
    }

    /// G11: the help text lists both in-scope options and no operand section (GNU's
    /// `unlink --help` has no `Arguments:` section, so the hidden operand must not show
    /// up as `[file]...  FILE`).
    #[test]
    fn help_lists_the_in_scope_options() {
        let t = help_text();
        assert!(t.contains("Usage: unlink FILE"), "{t}");
        assert!(t.contains("--help"), "{t}");
        assert!(t.contains("--version"), "{t}");
        assert!(
            !t.contains("Arguments:"),
            "the hidden FILE operand leaked into the help:\n{t}"
        );
        assert!(
            t.contains("Call the unlink function to remove the specified FILE."),
            "{t}"
        );
        assert!(
            version_text().starts_with("unlink (gvnix, GNU coreutils compatible) 9.4\n"),
            "{t}"
        );
    }
}
