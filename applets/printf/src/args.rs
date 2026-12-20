use gvnix_applet_api::prelude::*;

// In-scope operands (spec card §2): `FORMAT [ARG…]`, the escapes in FORMAT, and format
// reuse. `printf` has no options of its own: `--help`/`--version` are accepted only as the
// single argument (GNU 9.4 `printf.c` main: `if (argc == 2 && STREQ (argv[1], "--help"))`),
// and every other argument is data (spec card §6.1, `VERBATIM_ARGS`).
//
// Out of scope (spec card §3): `%n`. GNU 9.4 rejects it while scanning the format
// (`printf: %n: invalid conversion specification`, exit 1), which is what `run()` does —
// there is no flag for `parse()` to reject. See NOTES.md.

mod options {
    pub const FORMAT: &str = "FORMAT";
    pub const ARGUMENT: &str = "ARGUMENT";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

/// What a lone `--help`/`--version` argument asks for (GNU prints it and exits 0).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

#[derive(Clone, Debug)]
pub struct PrintfArgs {
    /// Set when the only argument is `--help` or `--version`.
    pub display: Option<Display>,
    /// The FORMAT operand (GNU's `argv[1]`), after the leading-`--` rule.
    pub format: Option<OsString>,
    /// The ARGUMENT operands (GNU's `argv[2..]`).
    pub arguments: Vec<OsString>,
}

// upstream: src/uu/printf/src/printf.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uu_app`,
// adapted). Same ids (`FORMAT`, `ARGUMENT`), same `ArgAction::Append` on ARGUMENT, same
// `allow_hyphen_values` (so `printf -%z` is a format, not an option) and the same disabled
// clap help/version flags. Two changes, both marked below: `--help`/`--version` are not
// declared as clap actions, because GNU accepts them only as the single argument and every
// other argument is data (`VERBATIM_ARGS`, 04 §8) — clap would print its own text for
// `printf --help x`; and `trailing_var_arg` keeps the whole vector as operands so the
// core's clap pass accepts any argument vector. The positional is never read by `parse()`:
// the arguments come from `ctx.args` (api-0.3).
pub fn command() -> clap::Command {
    clap::Command::new("printf")
        .about("Print ARGUMENT(s) according to FORMAT, or execute according to OPTION:")
        .override_usage("printf FORMAT [ARGUMENT]...\n  or:  printf OPTION")
        .infer_long_args(true)
        .args_override_self(true)
        .trailing_var_arg(true)
        .allow_hyphen_values(true)
        .disable_help_flag(true)
        .disable_version_flag(true)
        .arg(
            Arg::new(options::FORMAT)
                .value_parser(value_parser!(OsString))
                .allow_hyphen_values(true),
        )
        .arg(
            Arg::new(options::ARGUMENT)
                .action(ArgAction::Append)
                .value_parser(value_parser!(OsString))
                .allow_hyphen_values(true),
        )
}

// upstream: src/uu/printf/src/printf.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uu_app`'s
// `--help`/`--version` rows and `about`/`after_help`), with the wording of GNU coreutils
// 9.4 `printf.c` `usage()` instead of uucore's localization. Used only to render
// `printf --help`; parsing never sees it.
fn help_command() -> clap::Command {
    clap::Command::new("printf")
        .about("Print ARGUMENT(s) according to FORMAT, or execute according to OPTION:")
        .override_usage("printf FORMAT [ARGUMENT]...\n  or:  printf OPTION")
        .infer_long_args(true)
        .disable_help_flag(true)
        .disable_version_flag(true)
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
        .after_help(
            "FORMAT controls the output as in C printf.  Interpreted sequences are:\n\
             \n\
             \\\"      double quote\n\
             \\\\\\\\      backslash\n\
             \\a      alert (BEL)\n\
             \\b      backspace\n\
             \\c      produce no further output\n\
             \\e      escape\n\
             \\f      form feed\n\
             \\n      new line\n\
             \\r      carriage return\n\
             \\t      horizontal tab\n\
             \\v      vertical tab\n\
             \\NNN    byte with octal value NNN (1 to 3 digits)\n\
             \\xHH    byte with hexadecimal value HH (1 to 2 digits)\n\
             \\uHHHH  Unicode (ISO/IEC 10646) character with hex value HHHH (4 digits)\n\
             \\UHHHHHHHH  Unicode character with hex value HHHHHHHH (8 digits)\n\
             %%      a single %\n\
             %b      ARGUMENT as a string with '\\' escapes interpreted,\n\
             \t\texcept that octal escapes are of the form \\0 or \\0NNN\n\
             %q      ARGUMENT is printed in a format that can be reused as shell input,\n\
             \t\tescaping non-printable characters with the proposed POSIX $'' syntax.\n\
             \n\
             and all C format specifications ending with one of diouxXfeEgGcs, with\n\
             ARGUMENTs converted to proper type first. Variable widths are handled.\n",
        )
}

/// The text of `printf --help` (stdout, exit 0).
pub fn help_text() -> String {
    help_command().render_help().to_string()
}

/// The text of `printf --version` (stdout, exit 0).
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Printf as gvnix_applet_api::AppletImpl>::META)
}

// upstream: src/uu/printf/src/printf.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`print_formatted`'s operand handling: FORMAT = the first operand, ARGUMENT = the rest).
// Adapted: the operands are taken from `ctx.args` instead of the clap matches, following
// GNU 9.4 `printf.c` exactly — `--help`/`--version` only when they are the sole argument,
// then one leading `--` is dropped, then a missing operand is the usage error.
pub fn parse(_: &clap::ArgMatches, ctx: &ParseCtx) -> Result<PrintfArgs, UsageError> {
    let all: &[OsString] = &ctx.args;

    if all.len() == 1 {
        // GNU: `We directly parse options, rather than use parse_long_options, in order to
        // avoid accepting abbreviations.` — only the exact strings, and only alone.
        match all[0].as_encoded_bytes() {
            b"--help" => {
                return Ok(PrintfArgs {
                    display: Some(Display::Help),
                    format: None,
                    arguments: Vec::new(),
                });
            }
            b"--version" => {
                return Ok(PrintfArgs {
                    display: Some(Display::Version),
                    format: None,
                    arguments: Vec::new(),
                });
            }
            _ => {}
        }
    }

    // GNU: `if (1 < argc && STREQ (argv[1], "--")) { --argc; ++argv; }` — only a leading
    // `--` ends the options; past FORMAT every operand is data.
    let skip = usize::from(all.first().is_some_and(|a| a.as_encoded_bytes() == b"--"));
    let operands = &all[skip..];
    if operands.is_empty() {
        // `error (0, 0, _("missing operand")); usage (EXIT_FAILURE);`
        return Err(UsageError::new("missing operand"));
    }
    Ok(PrintfArgs {
        display: None,
        format: Some(operands[0].clone()),
        arguments: operands[1..].to_vec(),
    })
}

/// The arguments the core hands `parse()` (test helper, 04 §8).
#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "printf".into(),
        args: args.iter().map(OsString::from).collect(),
        ..Default::default()
    }
}

/// The matches the core would hand `parse()` (it always runs clap first).
#[cfg(test)]
pub(crate) fn matches_for(args: &[&str]) -> ArgMatches {
    command()
        .try_get_matches_from(std::iter::once("printf").chain(args.iter().copied()))
        .expect("printf accepts every argument vector")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> PrintfArgs {
        parse(&matches_for(args), &ctx_for(args)).expect("parse")
    }

    #[test]
    fn format_and_arguments_are_split_after_the_program() {
        let a = p(&["%s %d", "x", "1"]);
        assert_eq!(a.format.as_deref(), Some(OsStr::new("%s %d")));
        assert_eq!(a.arguments, vec![os("x"), os("1")]);
        assert_eq!(a.display, None);
        let a = p(&["only-format"]);
        assert_eq!(a.format.as_deref(), Some(OsStr::new("only-format")));
        assert!(a.arguments.is_empty());
    }

    /// GNU drops only a `--` that comes before the format; past it every operand is data.
    #[test]
    fn leading_double_dash_ends_the_options() {
        let a = p(&["--", "%s", "x"]);
        assert_eq!(a.format.as_deref(), Some(OsStr::new("%s")));
        assert_eq!(a.arguments, vec![os("x")]);
        let a = p(&["%s", "--"]);
        assert_eq!(a.arguments, vec![os("--")]);
        let a = p(&["--", "--", "x"]);
        assert_eq!(a.format.as_deref(), Some(OsStr::new("--")));
        assert_eq!(a.arguments, vec![os("x")]);
        // a lone `--` leaves no operand at all — see a_missing_operand_is_gnu_s_usage_error
        let e = parse(&matches_for(&["--"]), &ctx_for(&["--"])).expect_err("no operand");
        assert_eq!(e.message, "missing operand");
    }

    #[test]
    fn a_missing_operand_is_gnu_s_usage_error() {
        for args in [&[][..], &["--"][..]] {
            let e = parse(&matches_for(args), &ctx_for(args)).expect_err("no operand");
            assert_eq!(e.message, "missing operand");
        }
    }

    #[test]
    fn help_and_version_only_as_the_sole_argument() {
        assert_eq!(p(&["--help"]).display, Some(Display::Help));
        assert_eq!(p(&["--version"]).display, Some(Display::Version));
        assert_eq!(p(&["--help", "x"]).display, None);
        assert_eq!(p(&["x", "--help"]).display, None);
        assert_eq!(p(&["--help", "--help"]).display, None);
        assert_eq!(p(&["", "--help"]).display, None);
        // no abbreviations (GNU parses them itself, "in order to avoid accepting
        // abbreviations"), and not after a `--`
        assert_eq!(p(&["--he"]).display, None);
        assert_eq!(p(&["--he"]).format.as_deref(), Some(OsStr::new("--he")));
        let a = p(&["--", "--help"]);
        assert_eq!(a.display, None);
        assert_eq!(a.format.as_deref(), Some(OsStr::new("--help")));
    }

    /// A leading `--` is the option terminator and nothing else (src/printf.c:693-699: "The
    /// above handles --help and --version. Since there is no other invocation of getopt,
    /// handle '--' here"). Only a leading one is special.
    #[test]
    fn a_leading_double_dash_is_consumed_once() {
        let a = p(&["--", "--"]);
        assert_eq!(a.format.as_deref(), Some(OsStr::new("--")));
        assert!(a.arguments.is_empty());
        let a = p(&["x", "--"]);
        assert_eq!(a.format.as_deref(), Some(OsStr::new("x")));
        assert_eq!(a.arguments, vec![OsString::from("--")]);
    }

    /// Spec card §6.1: reserved-looking words are data, so `command()` must not claim them.
    #[test]
    fn reserved_looking_arguments_are_kept_as_data() {
        const _: [(); true as usize] = [(); crate::Printf::VERBATIM_ARGS as usize];
        for args in [
            vec!["--sql"],
            vec!["%s", "--emit", "jsonl"],
            vec!["-x"],
            vec!["-"],
            vec!["--sql", "--json"],
            vec!["%s\n", "--"],
            vec!["-%z"],
            vec!["", "x"],
        ] {
            let s: Vec<&str> = args.clone();
            let a = p(&s);
            let got: Vec<OsString> = a
                .format
                .clone()
                .into_iter()
                .chain(a.arguments.clone())
                .collect();
            assert_eq!(got, args, "{s:?}");
        }
    }

    #[test]
    fn help_text_lists_the_operands_and_escapes() {
        let h = help_text();
        for want in [
            "printf FORMAT [ARGUMENT]...",
            "--help",
            "--version",
            "\\c      produce no further output",
            "%b",
            "%q",
        ] {
            assert!(h.contains(want), "{want} missing from --help:\n{h}");
        }
    }

    fn os(s: &str) -> OsString {
        OsString::from(s)
    }
}
