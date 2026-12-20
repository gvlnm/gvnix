use crate::upstream::{Options, filter_flags_posix, filter_flags_vec};
use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2). Upstream `uu_app()` (`src/uu/echo/src/echo.rs`) declares
// `-n`, `-e`, `-E`, and the STRING operand; we keep those definitions in `help_command()`
// for `--help`, but `command()` must not let clap parse them (spec card §7.1): GNU treats
// only a leading cluster of `n`/`e`/`E` as options, and everything else as data.
//   -n — no trailing newline
//   -e — interpret escapes
//   -E — don't interpret escapes (default)
//   STRING… — operands (data)
//   --help / --version — only when the sole argument

mod options {
    pub const STRING: &str = "STRING";
    pub const NO_NEWLINE: &str = "no_newline";
    pub const ENABLE_BACKSLASH_ESCAPE: &str = "enable_backslash_escape";
    pub const DISABLE_BACKSLASH_ESCAPE: &str = "disable_backslash_escape";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

/// What a lone `--help`/`--version` argument asks for (GNU prints it and exits 0).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// One reading of the same argument vector: what to print, and how.
#[derive(Clone, Debug)]
pub struct Reading {
    /// The strings to print, in order (already separated from the leading flags).
    pub strings: Vec<OsString>,
    pub opts: Options,
    /// Set instead when the only argument is `--help` or `--version`.
    pub display: Option<Display>,
}

#[derive(Clone, Debug)]
pub struct EchoArgs {
    /// The default reading: what GNU does.
    pub plain: Reading,
    /// GNU's reading when `POSIXLY_CORRECT` is in the environment. `ParseCtx` carries no
    /// environment (04 §2), so `parse()` prepares both and `run()` picks with `ctx.env()`;
    /// nothing is *validated* at run time.
    pub posix: Reading,
}

// upstream: src/uu/echo/src/echo.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uu_app`,
// adapted): no options are declared, because every argument is data (`VERBATIM_ARGS`,
// spec card §6.1) and clap would otherwise eat `-n` and reject `-x`. The positional is not
// read by `parse()` (the arguments come from `ctx.args`, 04 §8 / api-0.3); it is what makes
// the core's clap pass accept every argument vector instead of reporting "unknown argument",
// and what keeps `echo --help` free of a bogus option list.
pub fn command() -> clap::Command {
    clap::Command::new("echo")
        .about("Echo the STRING(s) to standard output.")
        .override_usage("echo [SHORT-OPTION]... [STRING]...")
        .infer_long_args(true)
        .trailing_var_arg(true)
        .allow_hyphen_values(true)
        .disable_help_flag(true)
        .disable_version_flag(true)
        .arg(
            Arg::new(options::STRING)
                .action(ArgAction::Append)
                .value_parser(value_parser!(OsString)),
        )
}

// upstream: src/uu/echo/src/echo.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uu_app`
// option definitions: same ids, same short flags, no long names - GNU has none for -n/-e/-E)
// with English help text instead of uucore's localization, plus the `--help`/`--version`
// rows GNU's help lists. Used only to render `echo --help`; parsing never sees it.
fn help_command() -> clap::Command {
    clap::Command::new("echo")
        .about("Echo the STRING(s) to standard output.")
        .override_usage("echo [SHORT-OPTION]... [STRING]...\n  or:  echo LONG-OPTION")
        .infer_long_args(true)
        .args_override_self(true)
        .disable_help_flag(true)
        .disable_version_flag(true)
        .arg(
            Arg::new(options::NO_NEWLINE)
                .short('n')
                .help("do not output the trailing newline")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(options::ENABLE_BACKSLASH_ESCAPE)
                .short('e')
                .help("enable interpretation of backslash escapes")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(options::DISABLE_BACKSLASH_ESCAPE)
                .short('E')
                .help("disable interpretation of backslash escapes (default)")
                .action(ArgAction::SetTrue),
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
        .after_help(
            "If -e is in effect, the following sequences are recognized:\n\
             \n\
             \t\\\\     backslash\n\
             \t\\a     alert (BEL)\n\
             \t\\b     backspace\n\
             \t\\c     produce no further output\n\
             \t\\e     escape\n\
             \t\\f     form feed\n\
             \t\\n     new line\n\
             \t\\r     carriage return\n\
             \t\\t     horizontal tab\n\
             \t\\v     vertical tab\n\
             \t\\0NNN  byte with octal value NNN (1 to 3 digits)\n\
             \t\\xHH   byte with hexadecimal value HH (1 to 2 digits)\n\
             \n\
             NOTE: printf(1) is a preferred alternative, and `gvnix printf` is a\n\
             closer match to POSIX: echo's -n/-e behaviour varies between shells.",
        )
}

/// The text of `echo --help` (stdout, exit 0).
pub fn help_text() -> String {
    help_command().render_help().to_string()
}

/// The text of `echo --version` (stdout, exit 0). GNU prints its package and copyright.
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Echo as gvnix_applet_api::AppletImpl>::META)
}

// upstream: src/uu/echo/src/echo.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uumain`:
// the `--help`/`--version` check and the `filter_flags` call, both on the arguments the
// program was given — which is exactly `ctx.args`). Adapted: the result goes in `EchoArgs`,
// and the output is written in `run()` instead of process stdout.
pub fn parse(_: &clap::ArgMatches, ctx: &ParseCtx) -> Result<EchoArgs, UsageError> {
    // A `VERBATIM_ARGS` applet reads its arguments here, not from the clap matches: clap is
    // not a GNU parser and drops a leading `--` (04 §8, api-0.3 — the resolution of this
    // applet's CONTRACT_REQUEST).
    let all: &[OsString] = &ctx.args;
    Ok(EchoArgs {
        plain: reading(all, false),
        posix: reading(all, true),
    })
}

/// What the core hands `parse()`: the arguments of this invocation, unmodified (04 §8).
#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "echo".into(),
        args: args.iter().map(OsString::from).collect(),
        ..Default::default()
    }
}

/// The matches the core would hand `parse()` (it always runs clap first).
#[cfg(test)]
pub(crate) fn matches_for(args: &[&str]) -> ArgMatches {
    command()
        .try_get_matches_from(std::iter::once("echo").chain(args.iter().copied()))
        .expect("echo accepts every argument vector")
}

fn reading(all: &[OsString], posixly_correct: bool) -> Reading {
    // GNU: `if (argc == 2 && (STREQ (argv[1], "--help") || STREQ (argv[1], "--version")))`.
    // With POSIXLY_CORRECT set, GNU does not do this at all: `echo --help` prints `--help`.
    if !posixly_correct && all.len() == 1 {
        let only = all[0].as_encoded_bytes();
        let d = match only {
            b"--help" => Some(Display::Help),
            b"--version" => Some(Display::Version),
            _ => None,
        };
        if let Some(d) = d {
            return Reading {
                strings: Vec::new(),
                opts: Options::default(),
                display: Some(d),
            };
        }
    }
    let (strings, opts) = if posixly_correct {
        filter_flags_posix(all.to_vec())
    } else {
        filter_flags_vec(all.to_vec())
    };
    Reading {
        strings,
        opts,
        display: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The reading GNU uses with `POSIXLY_CORRECT` unset — the default behaviour.
    fn p(args: &[&str]) -> Reading {
        parse(&matches_for(args), &ctx_for(args))
            .expect("parse")
            .plain
    }

    /// The reading GNU uses when `POSIXLY_CORRECT` is set.
    fn pp(args: &[&str]) -> Reading {
        parse(&matches_for(args), &ctx_for(args))
            .expect("parse")
            .posix
    }

    #[test]
    fn every_argument_is_data_when_not_a_leading_flag() {
        assert_eq!(p(&["-x"]).strings, vec![OsString::from("-x")]);
        assert_eq!(p(&["-x"]).opts, Options::default());
        assert_eq!(p(&[]).strings, Vec::<OsString>::new());
        assert_eq!(p(&["a", "b"]).strings, vec![os("a"), os("b")]);
        assert_eq!(
            p(&["a", "--", "b"]).strings,
            vec![os("a"), os("--"), os("b")]
        );
        let a = p(&["-n", "--", "a"]);
        assert!(!a.opts.trailing_newline, "-n is a flag");
        assert_eq!(
            a.strings,
            vec![os("--"), os("a")],
            "`--` after a value is data"
        );
        assert_eq!(p(&["-"]).strings, vec![os("-")]);
        assert_eq!(p(&["-ex", "foo"]).strings, vec![os("-ex"), os("foo")]);
        assert_eq!(
            p(&["a", "-e", "b"]).strings,
            vec![os("a"), os("-e"), os("b")]
        );
        assert_eq!(p(&["--sql", "x"]).strings, vec![os("--sql"), os("x")]);
        assert_eq!(p(&["--help", "x"]).strings, vec![os("--help"), os("x")]);
        assert_eq!(p(&["--help", "x"]).display, None);
        assert_eq!(p(&["--ver"]).strings, vec![os("--ver")]);
        assert_eq!(p(&["--he"]).strings, vec![os("--he")]);
        assert_eq!(p(&["", "x"]).strings, vec![os(""), os("x")]);
    }

    /// GNU keeps a leading `--` as data (`cargo xtask gnu-run echo -- -- a` prints `-- a`).
    /// This test was `#[ignore]`d while the core handed the arguments only to clap, which
    /// removes a leading `--`; api-0.3's `ctx.args` resolved it (see NOTES.md).
    #[test]
    fn a_leading_double_dash_is_data() {
        assert_eq!(p(&["--"]).strings, vec![os("--")]);
        assert_eq!(p(&["--", "a"]).strings, vec![os("--"), os("a")]);
        assert_eq!(p(&["--", "--"]).strings, vec![os("--"), os("--")]);
        assert_eq!(
            p(&["--", "--", "x"]).strings,
            vec![os("--"), os("--"), os("x")]
        );
        assert_eq!(p(&["-n", "--", "a"]).strings, vec![os("--"), os("a")]);
    }

    #[test]
    fn leading_flag_clusters() {
        assert!(!p(&["-n", "hi"]).opts.trailing_newline);
        assert!(!p(&["-n", "hi"]).opts.escape);
        assert!(p(&["-ne", "hi"]).opts.escape);
        assert!(!p(&["-neE", "hi"]).opts.escape);
        assert!(!p(&["-e", "-E", "x"]).opts.escape);
        assert!(!p(&["-E", "-e", "-n", "x"]).opts.trailing_newline);
        assert_eq!(p(&["-e", "-x", "foo"]).strings, vec![os("-x"), os("foo")]);
        assert!(p(&["-e", "-x", "foo"]).opts.escape);
    }

    #[test]
    fn help_and_version_only_when_sole_argument() {
        assert_eq!(p(&["--help"]).display, Some(Display::Help));
        assert_eq!(p(&["--version"]).display, Some(Display::Version));
        assert_eq!(p(&["--help", "--help"]).display, None);
        assert_eq!(p(&["--version", "--version"]).display, None);
        assert_eq!(p(&["", "--help"]).display, None);
        assert_eq!(p(&["--help", ""]).display, None);
    }

    /// GNU coreutils 9.4 with `POSIXLY_CORRECT=1`, checked in the reference container: an
    /// option-like first argument other than `-n` is data, and escapes are always on.
    #[test]
    fn posixly_correct_reads_only_leading_n() {
        for arg in ["-ne", "--version", "-E -n 'foo'", "-nE 'foo'"] {
            let r = pp(&[arg]);
            assert_eq!(r.strings, vec![OsString::from(arg)], "{arg}");
            assert!(r.opts.escape && r.opts.trailing_newline, "{arg}");
        }
        let r = pp(&["-n", "foo"]);
        assert_eq!(r.strings, vec![os("foo")]);
        assert!(!r.opts.trailing_newline && r.opts.escape);
        let r = pp(&["-n", "-E", r"foo\cbar"]);
        assert_eq!(r.strings, vec![os(r"foo\cbar")]);
        assert!(r.opts.escape, "-E does not turn escapes off here");
        let r = pp(&["foo\\n"]);
        assert_eq!(r.strings, vec![os(r"foo\n")]);
        assert!(r.opts.escape && r.opts.trailing_newline);
        // `--help`/`--version` are never special in that mode
        assert_eq!(pp(&["--help"]).display, None);
        assert_eq!(pp(&["--help"]).strings, vec![os("--help")]);
        assert_eq!(pp(&["-n", "--help"]).strings, vec![os("--help")]);
        // the default reading of the same arguments is different
        assert!(!p(&["-n", "-E", r"foo\cbar"]).opts.escape);
    }

    #[test]
    fn help_text_lists_the_in_scope_options() {
        let h = help_text();
        for o in ["-n", "-e", "-E", "--help", "--version"] {
            assert!(h.contains(o), "{o} missing from --help:\n{h}");
        }
        assert!(help_text().contains("do not output the trailing newline"));
    }

    fn os(s: &str) -> OsString {
        OsString::from(s)
    }
}
