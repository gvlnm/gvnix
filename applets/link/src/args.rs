//! The command line: `command()` from upstream's `uu_app()` with GNU's usage and wording,
//! and `parse()` for the operand rules only GNU's `main` knows.
//!
//! GNU's `link` has no options of its own (spec card §3: none are out of scope either,
//! because there are none to refuse): `--help` and `--version` are the only options, and
//! `getopt` answers every other word with its own error before `link` looks at an operand
//! (measured: `link --definitely-invalid` → `unrecognized option`, `link -x` →
//! `invalid option -- 'x'`, both with the "Try" line and exit 1). Unknown and invalid
//! options are therefore left to the core's clap pass, which answers them in exactly
//! GNU's wording (`gvnix-applet-api`'s `clap_message`, 04 §2).
//!
//! `--help`/`--version` are printed wherever they appear — before the operands, between
//! them and after them alike (measured: `link a b --help` and `link s probe --help` both
//! print the help and create nothing) — and `parse()` returns them as [`Display`] instead
//! of checking the operand count, which GNU's option loop never reaches either.

use gvnix_applet_api::prelude::*;

// The option ids, taken from upstream (`src/uu/link/src/link.rs:14-16`, `uu_app`) so
// `command()` and `parse()` read as upstream's. `HELP`/`VERSION` are ours: upstream gets
// those from clap.
mod options {
    pub const FILES: &str = "FILES";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

/// What a `--help`/`--version` argument asks for: GNU prints the text and exits 0 from
/// wherever in the arguments it finds it (measured, see the module docs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// The validated arguments. The field names are GNU's variables where they exist: `file`
/// is the operand vector, `file[0]`/`file[1]` the two names.
#[derive(Clone, Debug)]
pub struct LinkArgs {
    /// The operands after `--`, in order: exactly two when `display` is `None`
    /// (`parse()` enforces GNU's counts, spec card §7 pitfalls 1 and 2).
    pub operands: Vec<OsString>,
    /// Set instead of the operand rules when `--help`/`--version` was given.
    pub display: Option<Display>,
}

// upstream: src/uu/link/src/link.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uu_app`,
// lines 39-53), adapted: upstream's `FILES` argument is `hide(true).required(true).num_args(2)`
// so clap itself answers a wrong operand count with "2 values required"; GNU instead prints
// `missing operand [after ‘a’]` / `extra operand ‘c’` with the "Try" line (spec card §7),
// which `parse()` produces, so the count is not clap's business here (as in `ln`, whose
// operands are likewise left to the applet). The usage line, the description and the two
// option rows are GNU's text (measured with `cargo xtask gnu-run link -- --help`).
// `--help`/`--version` are `SetTrue` flags with the ids the core recognises (04 §2);
// `infer_long_args(true)` is kept from upstream, and GNU abbreviates them too (measured:
// `link --hel` prints the help).
pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("link")
        .about("Call the link function to create a link named FILE2 to an existing FILE1.")
        // no `Usage: ` prefix here: the help template's `{usage-heading}` adds it
        // (as in `ln`, which the review of 2026-12 asked for after the doubled prefix)
        .override_usage("link FILE1 FILE2\n  or:  link OPTION")
        .help_template("{usage-heading} {usage}\n\n{about-with-newline}\n{options}\n{after-help}")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .after_help(concat!(
            "\n",
            "GNU coreutils online help: <https://www.gnu.org/software/coreutils/>\n",
            "Report any translation bugs to <https://translationproject.org/team/>\n",
            "Full documentation <https://www.gnu.org/software/coreutils/link>\n",
            "or available locally via: info '(coreutils) link invocation'\n"
        ))
        .args_override_self(true)
        .infer_long_args(true)
        .arg(
            Arg::new(HELP)
                .long(HELP)
                .display_order(1)
                .help("display this help and exit")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(VERSION)
                .long(VERSION)
                .display_order(2)
                .help("output version information and exit")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(FILES)
                .action(ArgAction::Append)
                .value_hint(clap::ValueHint::AnyPath)
                .value_parser(value_parser!(OsString)),
        )
}

/// `quote()` of an operand, in GNU's locale style: `‘x’` in a UTF-8 locale, `'x'` in the
/// C locale. GNU's `link` quotes the operand its operand-count messages name with `quote`
/// (measured: `link ‘a b’` names it `‘a b’`), while its `cannot create link` message uses
/// `quoteaf` (`src/run.rs`).
fn quote(s: &OsStr) -> String {
    quote_name(s, QuoteStyle::Locale)
}

/// The display GNU's option loop finds first: options are read left to right, and an
/// abbreviation of a long option is the option (measured: `link --hel` prints the help).
/// After `--` every word is an operand, so nothing there is an option.
fn display_in_order(c: &ParseCtx) -> Option<Display> {
    let mut after_ddash = false;
    for a in &c.args {
        let s = a.to_string_lossy(); // lint: allow(lossy) naming an option
        if after_ddash {
            continue;
        }
        if s == "--" {
            after_ddash = true;
            continue;
        }
        if s.starts_with("--") && "--help".starts_with(s.as_ref()) {
            return Some(Display::Help);
        }
        if s.starts_with("--") && "--version".starts_with(s.as_ref()) {
            return Some(Display::Version);
        }
    }
    None
}

pub fn parse(m: &clap::ArgMatches, c: &ParseCtx) -> Result<LinkArgs, UsageError> {
    let operands: Vec<OsString> = m
        .get_many::<OsString>(options::FILES)
        .map(|v| v.cloned().collect())
        .unwrap_or_default();

    // `case_GETOPT_HELP_CHAR`/`case_GETOPT_VERSION_CHAR` print and exit 0 wherever the
    // option was found; the operand rules are after the loop and never reached (measured).
    // Which of the two comes first is the option loop's order (measured:
    // `link --version --help` prints the version); the flags only say that one was found.
    if m.get_flag(options::HELP) || m.get_flag(options::VERSION) {
        // `display_in_order` reads the command line itself; if it finds nothing (an empty
        // or mismatched `ParseCtx.args`), fall back to the flags, which say one was given:
        // `run` must never index the operands (it panics with <2 operands, or makes a
        // link), and GNU's option loop never reached the operand rules either. With both
        // flags set and no order to read, `--help` wins.
        let display = display_in_order(c).or(Some(if m.get_flag(options::HELP) {
            Display::Help
        } else {
            Display::Version
        }));
        return Ok(LinkArgs { operands, display });
    }

    // The operand counts, in GNU's order (spec card §7 pitfalls 1 and 2, measured):
    // none — `missing operand` + the Try line; one — `missing operand after ‘a’`; three or
    // more — `extra operand ‘c’`, naming the third operand whatever follows it. The usage
    // exit of `link` is `EXIT_FAILURE`, 1, which is the applet's `USAGE_EXIT` (04 §2), so
    // no `with_code` is needed; the "Try 'link --help'" line comes from `hint`.
    match operands.len() {
        0 => return Err(UsageError::new("missing operand")),
        1 => {
            return Err(UsageError::new(format!(
                "missing operand after {}",
                quote(&operands[0])
            )));
        }
        2 => {}
        _ => {
            return Err(UsageError::new(format!(
                "extra operand {}",
                quote(&operands[2])
            )));
        }
    }
    Ok(LinkArgs {
        operands,
        display: None,
    })
}

/// The text of `link --help`: gvnix's rendering of `command()`, whose usage lines, option
/// rows and help strings are GNU's (measured). See NOTES.md.
pub fn help_text() -> String {
    command().render_help().to_string()
}

/// The text of `link --version` (stdout, exit 0). GNU prints its package and copyright;
/// gvnix names itself, as the other applets do.
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Link as gvnix_applet_api::AppletImpl>::META)
}

#[cfg(test)]
pub(crate) fn matches_for(args: &[&str]) -> clap::ArgMatches {
    command()
        .try_get_matches_from(std::iter::once("link").chain(args.iter().copied()))
        .expect("matches")
}

#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "link".into(),
        args: args.iter().map(OsString::from).collect(),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> LinkArgs {
        parse(&matches_for(args), &ctx_for(args)).expect("parse")
    }

    fn err(args: &[&str]) -> UsageError {
        parse(&matches_for(args), &ctx_for(args)).expect_err("usage error")
    }

    /// The two operands, in order, with nothing else.
    #[test]
    fn the_two_operands_are_the_arguments() {
        let a = p(&["a", "b"]);
        assert_eq!(a.operands, [OsString::from("a"), OsString::from("b")]);
        assert_eq!(a.display, None);
        // an operand that looks like an option is still an operand after `--`
        let a = p(&["--", "-x", "b"]);
        assert_eq!(a.operands, [OsString::from("-x"), OsString::from("b")]);
    }

    /// GNU's operand counts (spec card §7 pitfalls 1 and 2): the message, the "Try" line
    /// and the status 1 (the applet's `USAGE_EXIT`).
    #[test]
    fn the_operand_counts_are_gnu_s() {
        let e = err(&[]);
        assert_eq!(e.message, "missing operand");
        assert!(e.hint);
        assert_eq!(e.code, None);

        let e = err(&["a"]);
        assert_eq!(e.message, "missing operand after ‘a’");
        assert!(e.hint);

        // the operand with a space keeps its text inside the quotes
        let e = err(&["a b"]);
        assert_eq!(e.message, "missing operand after ‘a b’");

        // three or more: the third operand is the one named, whatever follows it
        let e = err(&["a", "b", "c"]);
        assert_eq!(e.message, "extra operand ‘c’");
        assert!(e.hint);
        let e = err(&["a", "b", "c", "d"]);
        assert_eq!(e.message, "extra operand ‘c’");
    }

    /// `--help`/`--version` win over the operand rules wherever they sit (measured), and
    /// an abbreviation of a long option is the option (GNU's getopt does too).
    #[test]
    fn help_and_version_end_the_run() {
        for args in [
            &["--help"][..],
            &["--hel"][..],
            &["a", "b", "--help"][..],
            &["--help", "a", "b"][..],
        ] {
            let a = p(args);
            assert_eq!(a.display, Some(Display::Help), "{args:?}");
        }
        for args in [
            &["--version"][..],
            &["--vers"][..],
            &["a", "--version", "b"][..],
        ] {
            let a = p(args);
            assert_eq!(a.display, Some(Display::Version), "{args:?}");
        }
        // both at once: the first one found wins, as in GNU's option loop
        assert_eq!(p(&["--help", "--version"]).display, Some(Display::Help));
        assert_eq!(p(&["--version", "--help"]).display, Some(Display::Version));
    }

    /// The flags carry the display even when `ParseCtx.args` is empty (an empty or
    /// mismatched context must never let `--help`/`--version` reach the operand rules or
    /// the link code): the fallback to `m.get_flag` is what this pins.
    #[test]
    fn help_and_version_come_from_the_flags_when_the_ctx_is_empty() {
        for (args, want) in [
            (&["--help"][..], Display::Help),
            (&["--hel"][..], Display::Help),
            (&["--version"][..], Display::Version),
            (&["--vers"][..], Display::Version),
            (&["a", "b", "--help"][..], Display::Help),
        ] {
            let m = matches_for(args);
            let empty = ctx_for(&[]); // ParseCtx.args: nothing at all
            let a = parse(&m, &empty).expect("parse");
            assert_eq!(a.display, Some(want), "{args:?}");
        }
    }

    /// The help lists every in-scope option (G11) and the usage lines are GNU's.
    #[test]
    fn the_help_is_gnu_s() {
        let h = help_text();
        // the help STARTS with GNU's usage line: the template's `{usage-heading} {usage}`
        // must not double the `Usage: ` prefix (`contains` hid that, the review found)
        assert!(
            h.starts_with("Usage: link FILE1 FILE2\n"),
            "the help starts with the usage line, got:\n{h}"
        );
        for want in [
            "Usage: link FILE1 FILE2",
            "or:  link OPTION",
            "Call the link function to create a link named FILE2 to an existing FILE1.",
            "--help",
            "--version",
        ] {
            assert!(h.contains(want), "the help holds {want:?}");
        }
        assert!(version_text().starts_with("link (gvnix, GNU coreutils compatible) 9.4\n"));
    }
}
