use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2): `--all`, `--ignore=N`, `--help`, `--version`.
//
// upstream: `vendor/uutils-coreutils/src/uu/nproc/src/nproc.rs`@
// dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uu_app`), adapted (08 §1.1): the two option ids
// and `infer_long_args(true)` are upstream's; `--help`/`--version` are declared as GNU's own
// long-only options because the core's auto-generated ones are not GNU's texts (uname,
// dirname do the same); `--ignore` keeps upstream's `default_value("0")` but takes the value
// as bytes, since GNU validates it itself (`invalid number: ‘x’`, exit 1) rather than letting
// clap word it; and the operand position is GNU's, which accepts none at all.

/// What `--help`/`--version` asks for. glibc prints it inside the option loop and exits, so
/// it wins over an operand (measured: `nproc --help x` and `nproc x --help` both print help).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

#[derive(Clone, Debug, Default)]
pub struct NprocArgs {
    /// `--all`: the configured processors, not the ones this process may use.
    pub all: bool,
    /// `--ignore=N`, already validated (see [`parse_ignore`]).
    pub ignore: u64,
    /// Set only by `--help`/`--version`; then nothing else happens.
    pub display: Option<Display>,
}

mod options {
    pub const ALL: &str = "all";
    pub const IGNORE: &str = "ignore";
    pub const OPERAND: &str = "operand";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("nproc")
        // GNU 9.4's own summary line (`cargo xtask gnu-run nproc -- --help`); upstream's is
        // about "cores" and mentions the OpenMP variables, which GNU's does not.
        .about(
            "Print the number of processing units available to the current process,\n\
             which may be less than the number of online processors",
        )
        .override_usage("nproc [OPTION]...")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .args_override_self(true)
        .infer_long_args(true)
        .arg(
            Arg::new(ALL)
                .long(ALL)
                .action(ArgAction::SetTrue)
                .help("print the number of installed processors"),
        )
        .arg(
            Arg::new(IGNORE)
                .long(IGNORE)
                .value_name("N")
                .default_value("0")
                .value_parser(value_parser!(OsString))
                .help("if possible, exclude N processing units"),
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
        // GNU nproc takes no operand: it exists so the core words the complaint GNU words
        // (`extra operand ‘x’`, exit 1). Hidden, because GNU's `--help` has no `Arguments`
        // section (`uname`, `dirname` do the same).
        .arg(
            Arg::new(OPERAND)
                .hide(true)
                .num_args(0..)
                .value_parser(value_parser!(OsString)),
        )
}

/// The text of `nproc --help` (stdout, exit 0).
pub fn help_text() -> String {
    command().render_help().to_string()
}

/// The text of `nproc --version` (stdout, exit 0), gvnix's own as in the other coreutils
/// applets (`echo`, `dirname`, `uname`).
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Nproc as gvnix_applet_api::AppletImpl>::META)
}

// upstream: src/uu/nproc (`uumain`'s `matches.get_one::<usize>(OPT_IGNORE)` and the
// `value_parser` closure), replaced by GNU 9.4's own reading of the option: `xstrtoumax`
// with base 10 and no size suffix. Measured in the reference image (2026-12-02): leading C
// whitespace and one `+` are allowed, a value must then be all digits and end there, so
// ` 1` and `+5` and `007` count, while `1 `, `1K`, `-1`, `+ 1` and `1.0` are
// `invalid number`. Upstream's `usize::trim().parse()` accepts `1 ` and `-1` (as MAX), and
// turns an overflow into `usize::MAX` and prints `1`; GNU reports
// `Value too large for defined data type` and exits 1.
fn parse_ignore(v: &OsStr) -> Result<u64, UsageError> {
    let b = v.as_encoded_bytes();
    let mut i = 0;
    while b
        .get(i)
        .is_some_and(|c| crate::upstream::nproc::is_c_space(*c))
    {
        i += 1;
    }
    if b.get(i) == Some(&b'+') {
        i += 1;
    }
    let start = i;
    while b.get(i).is_some_and(u8::is_ascii_digit) {
        i += 1;
    }
    let digits = &b[start..i];
    // no digits, or anything at all after them: GNU's parser stopped before the end
    if digits.is_empty() || i != b.len() {
        return Err(invalid_number(v, None));
    }
    let mut n: u64 = 0;
    for &d in digits {
        n = match n
            .checked_mul(10)
            .and_then(|m| m.checked_add(u64::from(d - b'0')))
        {
            Some(x) => x,
            None => {
                return Err(invalid_number(
                    v,
                    Some("Value too large for defined data type"),
                ));
            }
        };
    }
    Ok(n)
}

/// GNU's whole complaint: `invalid number: ‘V’`, plus the strerror text `xstrtoumax` left in
/// `errno` when there is one. GNU `error (EXIT_FAILURE, …)`: exit 1, no “Try” line.
fn invalid_number(v: &OsStr, errno: Option<&str>) -> UsageError {
    let mut m = format!("invalid number: {}", quote_name(v, QuoteStyle::Locale));
    if let Some(e) = errno {
        m.push_str(": ");
        m.push_str(e);
    }
    UsageError::fatal(m, 1)
}

// upstream: src/uu/nproc `uumain` (clap does the option loop upstream, and its `nproc`
// binary has no operand check at all). Added from GNU 9.4 `nproc.c`: after the loop,
// `if (optind < argc) error (EXIT_FAILURE, 0, "extra operand %s", quote (argv[optind]))`,
// which names the **first** operand (measured: `nproc x y` → `extra operand ‘x’`).
pub fn parse(m: &clap::ArgMatches, _: &ParseCtx) -> Result<NprocArgs, UsageError> {
    use options::*;
    let display = if m.get_flag(HELP) {
        Some(Display::Help)
    } else if m.get_flag(VERSION) {
        Some(Display::Version)
    } else {
        None
    };
    if let Some(d) = display {
        return Ok(NprocArgs {
            display: Some(d),
            ..NprocArgs::default()
        });
    }
    // GNU validates each option as it reads it, before it looks at the operands at all
    // (measured: `nproc x --ignore=x` prints `invalid number: ‘x’`).
    let ignore_raw = m
        .get_one::<OsString>(IGNORE)
        .cloned()
        .unwrap_or_else(|| OsString::from("0")); // clap's default_value guarantees Some
    let ignore = parse_ignore(ignore_raw.as_os_str())?;
    if let Some(extra) = m.get_many::<OsString>(OPERAND).into_iter().flatten().next() {
        return Err(UsageError::new(format!(
            "extra operand {}",
            quote_name(extra.as_os_str(), QuoteStyle::Locale)
        )));
    }
    Ok(NprocArgs {
        all: m.get_flag(ALL),
        ignore,
        display: None,
    })
}

/// What the core hands `parse()`: the arguments of this invocation (04 §8). `parse()` reads
/// none of them: the core validated every option it passed on. The tests build a `ParseCtx`
/// the way the core does (the `uname`, `dirname` pattern).
#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "nproc".into(),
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
        .try_get_matches_from(std::iter::once("nproc").chain(args.iter().copied()))
        .unwrap_or_else(|e| panic!("clap must accept {args:?}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `--ignore=V` through the real parser: the value, or GNU's whole message.
    fn ignore(v: &str) -> Result<u64, String> {
        let arg = format!("--ignore={v}");
        let m = matches_for(&[arg.as_str()]);
        parse(&m, &ctx_for(&[arg.as_str()]))
            .map(|a| a.ignore)
            .map_err(|e| e.message.clone())
    }

    /// The first message of the usage error `args` produces, with its exit code and whether
    /// GNU's Try line goes with it.
    fn error_of(args: &[&str]) -> (String, Option<u8>, bool) {
        let m = matches_for(args);
        let e = parse(&m, &ctx_for(args)).expect_err(&format!("{args:?} is not a valid call"));
        (e.message.clone(), e.code, e.hint)
    }

    #[test]
    fn ignore_accepts_what_gnu_does() {
        // (value, GNU 9.4 in the reference image: Ok(n), or Err(the message it printed))
        let cases: &[(&str, Result<u64, &str>)] = &[
            ("0", Ok(0)),
            ("1", Ok(1)),
            ("007", Ok(7)),
            ("+5", Ok(5)),
            (" 1", Ok(1)),
            ("\t1", Ok(1)),
            ("\n1", Ok(1)),
            ("18446744073709551615", Ok(u64::MAX)),
            // too large for u64: xstrtoumax reports ERANGE, GNU names the errno
            (
                "99999999999999999999",
                Err(
                    "invalid number: ‘99999999999999999999’: Value too large for defined data type",
                ),
            ),
            (
                "18446744073709551616",
                Err(
                    "invalid number: ‘18446744073709551616’: Value too large for defined data type",
                ),
            ),
            ("", Err("invalid number: ‘’")),
            ("x", Err("invalid number: ‘x’")),
            ("1x", Err("invalid number: ‘1x’")),
            ("5x", Err("invalid number: ‘5x’")),
            ("1 ", Err("invalid number: ‘1 ’")),
            (" 1 ", Err("invalid number: ‘ 1 ’")),
            ("1\t", Err("invalid number: ‘1\\t’")),
            ("1\n", Err("invalid number: ‘1\\n’")),
            ("-1", Err("invalid number: ‘-1’")),
            ("  -1", Err("invalid number: ‘  -1’")),
            ("+ 1", Err("invalid number: ‘+ 1’")),
            ("+", Err("invalid number: ‘+’")),
            ("-", Err("invalid number: ‘-’")),
            ("1K", Err("invalid number: ‘1K’")),
            ("K", Err("invalid number: ‘K’")),
            ("0x1", Err("invalid number: ‘0x1’")),
            ("1.0", Err("invalid number: ‘1.0’")),
            ("1:", Err("invalid number: ‘1:’")),
            ("١٢", Err("invalid number: ‘١٢’")),
        ];
        for (v, want) in cases {
            let got = ignore(v);
            match want {
                Ok(n) => assert_eq!(got, Ok(*n), "--ignore={v:?}"),
                Err(msg) => assert_eq!(got, Err(msg.to_string()), "--ignore={v:?}"),
            }
        }
    }

    #[test]
    fn ignore_error_is_fatal_with_exit_1_and_no_try_line() {
        // GNU: `nproc: invalid number: ‘x’` alone on stderr, status 1 (no usage line).
        let (msg, code, hint) = error_of(&["--ignore=x"]);
        assert_eq!(msg, "invalid number: ‘x’");
        assert_eq!(code, Some(1));
        assert!(!hint, "GNU prints no Try line here");
    }

    #[test]
    fn an_operand_is_the_first_one_named() {
        // GNU nproc.c: `error (EXIT_FAILURE, 0, "extra operand %s", quote (argv[optind]))`
        // then the Try line, so unlike the invalid number this one does print it.
        for (args, want) in [
            (vec!["x"], "extra operand ‘x’"),
            (vec!["-"], "extra operand ‘-’"),
            (vec!["--", "x"], "extra operand ‘x’"),
            (vec!["--ignore=1", "x"], "extra operand ‘x’"),
            (vec!["x", "y"], "extra operand ‘x’"),
            (vec!["--", "--ignore=1"], "extra operand ‘--ignore=1’"),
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
    fn the_number_error_wins_over_the_operand() {
        // GNU validates each option inside its loop and only then looks at the operands.
        let (msg, ..) = error_of(&["x", "--ignore=x"]);
        assert_eq!(msg, "invalid number: ‘x’");
    }

    #[test]
    fn flags_default_to_off_and_zero() {
        let m = matches_for(&[]);
        let a = parse(&m, &ctx_for(&[])).expect("no arguments");
        assert!(!a.all);
        assert_eq!(a.ignore, 0);
        assert_eq!(a.display, None);
    }

    #[test]
    fn all_flag_and_its_prefixes() {
        // glibc's long-option abbreviation, which `infer_long_args(true)` gives (measured:
        // `--a`, `--al`, `--all` all print the configured count; `-a` is not an option).
        for flag in ["--all", "--al", "--a"] {
            let m = matches_for(&[flag]);
            assert!(parse(&m, &ctx_for(&[flag])).expect(flag).all, "{flag}");
        }
    }

    #[test]
    fn ignore_prefixes_reach_the_one_option() {
        for flag in ["--i", "--ig", "--ignore"] {
            let arg = format!("{flag}=2");
            let m = matches_for(&[arg.as_str()]);
            assert_eq!(
                parse(&m, &ctx_for(&[arg.as_str()])).expect(flag).ignore,
                2,
                "{flag}"
            );
        }
    }

    #[test]
    fn last_ignore_wins() {
        // `args_override_self(true)`: GNU's loop overwrites, so
        // `--ignore=1 --ignore=2` subtracted 2 in the reference image.
        let m = matches_for(&["--ignore=1", "--ignore=2"]);
        assert_eq!(
            parse(&m, &ctx_for(&["--ignore=1", "--ignore=2"]))
                .expect("two values")
                .ignore,
            2
        );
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
            "--all",
            "--ignore <N>",
            "--help",
            "--version",
            "print the number of installed processors",
            "if possible, exclude N processing units",
            "display this help and exit",
            "output version information and exit",
            "nproc [OPTION]...",
            // GNU's summary line, in GNU's words (measured against `--help` in the image).
            "Print the number of processing units available to the current process",
            "which may be less than the number of online processors",
        ] {
            assert!(h.contains(o), "{o} missing from --help:\n{h}");
        }
        // nproc takes no operand, so GNU's help has no `Arguments:` section either.
        assert!(!h.contains("Arguments:"), "--help lists an operand:\n{h}");
    }

    #[test]
    fn version_text_names_gvnix_and_the_gnu_reference() {
        let v = version_text();
        assert!(
            v.starts_with("nproc (gvnix, GNU coreutils compatible) 9.4\n"),
            "{v}"
        );
        assert!(v.contains("Tested against GNU coreutils 9.4"), "{v}");
    }
}
