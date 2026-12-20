use gvnix_applet_api::prelude::*;

// Spec card §2 (in-scope flags), declared in GNU's `long_options` order
// (`dircolors.c:83-89`: b, c, p, print-ls-colors, help, version) — the order an ambiguity
// message would list them in (04 §2: the core checks argv against this table the way
// glibc `getopt_long` would, so `invalid option -- 'h'` and `unrecognized option '--bogus'`
// are the core's, not repeated here).

const BOURNE_SHELL: &str = "bourne-shell";
const C_SHELL: &str = "c-shell";
const PRINT_DATABASE: &str = "print-database";
const PRINT_LS_COLORS: &str = "print-ls-colors";
const HELP: &str = "help";
const VERSION: &str = "version";
const FILE: &str = "file";

/// The text of `dircolors --version` (stdout, exit 0). GNU prints its package and
/// copyright; gvnix says who wrote it and which GNU it was written to match (08 §2 —
/// the same shape as `yes`/`expr`'s; the `--help` text stays GNU's, per house style).
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Dircolors as gvnix_applet_api::AppletImpl>::META)
}

/// The shell syntax of the output: `-b`/`--sh`/`--bourne-shell` (Bourne) or
/// `-c`/`--csh`/`--c-shell` (C), or guessed from `$SHELL` (`dircolors.c:128-143`:
/// basename exactly `csh` or `tcsh` → C, any other non-empty value → Bourne).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellSyntax {
    Bourne,
    Csh,
}

/// What this invocation prints instead of parsing a database: `--help` or `--version`,
/// printed inside GNU's option loop and exited on there (`dircolors.c:451-453`, via
/// `case_GETOPT_HELP_CHAR` / `case_GETOPT_VERSION_CHAR`), before any other check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// Validated arguments. `parse` applies GNU's checks of `main` (`dircolors.c:459-489`) in
/// GNU's order, each as a `UsageError` with GNU's text.
#[derive(Clone, Debug)]
pub struct DircolorsArgs {
    /// `-p`/`--print-database`: print the built-in database and read nothing else.
    pub print_database: bool,
    /// `--print-ls-colors`: one escaped display line per entry; no shell prefix or suffix.
    pub print_ls_colors: bool,
    /// The shell syntax: the explicit flag, or the `$SHELL` guess. `None` only with
    /// `--print-ls-colors`, where GNU never looks at `$SHELL` (`dircolors.c:500-509`);
    /// also `None` with `-p`, whose branch never infers a syntax.
    pub shell: Option<ShellSyntax>,
    /// The `FILE` operands. GNU reads only the first (`dircolors.c:512-516`); more than
    /// one is an error it reports during option parsing, before it opens anything.
    pub operands: Vec<OsString>,
    /// `--help`/`--version`, if one was given; the core truncates the arguments at it.
    pub display: Option<Display>,
}

/// The CLI (spec card §2). GNU's optstring is `"bcp"` — no `h`, no `V` — so `-h` and `-V`
/// are invalid options (measured: `dircolors -h` → `invalid option -- 'h'`), and clap's
/// automatic `--help`/`--version` are disabled in favour of `SetTrue` flags with GNU's
/// ids. GNU has **no** `+` optstring: options are read anywhere, after operands too
/// (measured: `dircolors nope -p` is the `-p`-with-operand error), so the operand list
/// must not be `trailing_var_arg`.
pub fn command() -> clap::Command {
    Command::new("dircolors")
        .about("Output commands to set the LS_COLORS environment variable.")
        .override_usage("dircolors [OPTION]... [FILE]")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .args_override_self(true)
        // GNU's getopt_long abbreviates a long option by any unambiguous prefix.
        .infer_long_args(true)
        .arg(
            Arg::new(BOURNE_SHELL)
                .short('b')
                .long("bourne-shell")
                .alias("sh")
                .action(ArgAction::SetTrue)
                .help("output Bourne shell code to set LS_COLORS"),
        )
        .arg(
            Arg::new(C_SHELL)
                .short('c')
                .long("c-shell")
                .alias("csh")
                .action(ArgAction::SetTrue)
                .help("output C shell code to set LS_COLORS"),
        )
        .arg(
            Arg::new(PRINT_DATABASE)
                .short('p')
                .long("print-database")
                .action(ArgAction::SetTrue)
                .help("output defaults"),
        )
        .arg(
            Arg::new(PRINT_LS_COLORS)
                .long("print-ls-colors")
                .action(ArgAction::SetTrue)
                .help("output fully escaped colors for display"),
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
            Arg::new(FILE)
                .action(ArgAction::Append)
                .num_args(0..)
                .value_parser(value_parser!(OsString))
                .help("FILE"),
        )
        // GNU's own prose after the option table (`dircolors --help` of coreutils 9.4).
        .after_help(
            "If FILE is specified, read it to determine which colors to use for which\n\
             file types and extensions.  Otherwise, a precompiled database is used.\n\
             For details on the format of these files, run 'dircolors --print-database'.",
        )
}

/// The last of `-b`/`-c`/`--sh`/`--csh`/… wins: GNU's loop just assigns `syntax` per
/// option (`dircolors.c:434-441`), so `-bc` prints C shell code and `-cb` Bourne code
/// (measured; upstream's `test_overridable_args` pins the same). clap records *where*
/// each flag was seen: `indices_of` yields one position per occurrence, counted in
/// character positions along the whole argument vector — short clusters too (`-bc`
/// reports its `b` at position 1 and its `c` at 2) — so the larger index is the last
/// flag, whatever spelling, cluster or `--`/operand mixing it came in.
fn last_explicit_syntax(m: &clap::ArgMatches) -> Option<ShellSyntax> {
    let bourne_ix: Vec<usize> = m.indices_of(BOURNE_SHELL)?.collect();
    let csh_ix: Vec<usize> = m.indices_of(C_SHELL)?.collect();
    let bourne = bourne_ix.iter().copied().max()?;
    let csh = csh_ix.iter().copied().max()?;
    Some(if csh > bourne {
        ShellSyntax::Csh
    } else {
        ShellSyntax::Bourne
    })
}

/// `$SHELL` → the syntax it names (`dircolors.c:128-143`): unset or empty is no answer;
/// otherwise the basename must be exactly `csh` or `tcsh` for C shell code, and anything
/// else is Bourne code. (`/bin/xcsh` is Bourne, measured against the source: `STREQ`,
/// not a suffix test — spec card §7 pitfall 1 says "a name ending in csh", which the
/// reference does not implement.) The basename is GNU's `last_component`: everything
/// after the *last* `/`, trailing slashes kept — so `/bin/csh/` and
/// `/usr/local/bin/tcsh//` name the empty string and are Bourne (measured).
fn guess_shell_syntax(env: &std::collections::BTreeMap<OsString, OsString>) -> Option<ShellSyntax> {
    let shell = env.get(&OsString::from("SHELL"))?;
    let shell = shell.to_string_lossy(); // lint: allow(lossy) only to match the ASCII names csh/tcsh
    if shell.is_empty() {
        return None;
    }
    let last = match shell.rfind('/') {
        Some(i) => &shell[i + 1..],
        None => &shell[..],
    };
    Some(if last == "csh" || last == "tcsh" {
        ShellSyntax::Csh
    } else {
        ShellSyntax::Bourne
    })
}

/// clap matches → typed arguments (spec card §2): GNU's `main` checks of `dircolors.c:459-489`,
/// in its order.
pub fn parse(m: &ArgMatches, c: &ParseCtx) -> Result<DircolorsArgs, UsageError> {
    let print_database = m.get_flag(PRINT_DATABASE);
    let print_ls_colors = m.get_flag(PRINT_LS_COLORS);
    let operands: Vec<OsString> = m
        .get_many::<OsString>(FILE)
        .map(|v| v.cloned().collect())
        .unwrap_or_default();
    let display = if m.get_flag(HELP) {
        Some(Display::Help)
    } else if m.get_flag(VERSION) {
        Some(Display::Version)
    } else {
        None
    };
    // `--help`/`--version` exit inside the option loop, before every check below (the core
    // has already truncated the arguments at the option).
    if display.is_some() {
        return Ok(DircolorsArgs {
            print_database,
            print_ls_colors,
            shell: None,
            operands,
            display,
        });
    }

    let bourne = m.get_flag(BOURNE_SHELL);
    let csh = m.get_flag(C_SHELL);
    let explicit = match (bourne, csh) {
        (true, false) => Some(ShellSyntax::Bourne),
        (false, true) => Some(ShellSyntax::Csh),
        // Both seen: the last one in argv wins (measured: `-bc` → C, `-cb` → Bourne).
        (true, true) => last_explicit_syntax(m),
        (false, false) => None,
    };

    // `dircolors.c:461-468`: the non-shell output options and a shell syntax are exclusive.
    if (print_database || print_ls_colors) && explicit.is_some() {
        return Err(UsageError::new(
            "the options to output non shell syntax,\n\
             and to select a shell syntax are mutually exclusive",
        ));
    }
    // `dircolors.c:470-476`.
    if print_database && print_ls_colors {
        return Err(UsageError::new(
            "options --print-database and --print-ls-colors are mutually exclusive",
        ));
    }
    // `dircolors.c:478-489`: at most one FILE operand — and only with `-p`, where even
    // one is "extra" (`(!print_database) < argc`). `quote()` is the locale quoting.
    if print_database {
        if let Some(extra) = operands.first() {
            return Err(UsageError::new(format!(
                "extra operand {}\nfile operands cannot be combined with --print-database (-p)",
                quote_name(extra, QuoteStyle::Locale)
            )));
        }
    } else if operands.len() > 1 {
        return Err(UsageError::new(format!(
            "extra operand {}",
            quote_name(&operands[1], QuoteStyle::Locale)
        )));
    }

    // `dircolors.c:491-509`: inside the database-printing branch `$SHELL` is never
    // looked at; otherwise, with neither `-b` nor `-c`, the syntax comes from `$SHELL`
    // — and `--print-ls-colors` never needs one either. `error(EXIT_FAILURE, 0, …)`:
    // `<prog>: <text>`, no Try line — `UsageError::fatal`.
    let mut shell = explicit;
    if shell.is_none() && !print_database && !print_ls_colors {
        shell = guess_shell_syntax(&c.env);
        if shell.is_none() {
            return Err(UsageError::fatal(
                "no SHELL environment variable, and no shell type option given",
                1,
            ));
        }
    }

    Ok(DircolorsArgs {
        print_database,
        print_ls_colors,
        shell,
        operands,
        display,
    })
}

#[cfg(test)]
pub(crate) fn matches_for(argv: &[&str]) -> clap::ArgMatches {
    command()
        .try_get_matches_from(std::iter::once("dircolors").chain(argv.iter().copied()))
        .expect("matches")
}

/// The `ParseCtx` the tests parse under: `$SHELL=bash`, so a syntax-less invocation has
/// an answer unless the test clears it.
#[cfg(test)]
pub(crate) fn ctx_for(argv: &[&str]) -> ParseCtx {
    ParseCtx {
        args: argv.iter().map(OsString::from).collect(),
        env: [(OsString::from("SHELL"), OsString::from("/bin/bash"))]
            .into_iter()
            .collect(),
        ..ParseCtx::default()
    }
}

#[cfg(test)]
pub(crate) fn parse_of(argv: &[&str]) -> DircolorsArgs {
    parse(&matches_for(argv), &ctx_for(argv)).expect("parse")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(argv: &[&str]) -> DircolorsArgs {
        parse_of(argv)
    }

    /// Spec card §2: each in-scope option, in each spelling, sets what it should.
    #[test]
    fn every_option_sets_what_it_should() {
        for a in ["-b", "--sh", "--bourne-shell", "--bourne"] {
            let p = p(&[a]);
            assert!(p.shell == Some(ShellSyntax::Bourne), "{a}");
        }
        for a in ["-c", "--csh", "--c-shell", "--c"] {
            let p = p(&[a]);
            assert!(p.shell == Some(ShellSyntax::Csh), "{a}");
        }
        assert!(p(&["-p"]).print_database);
        assert!(p(&["--print-database"]).print_database);
        assert!(p(&["--print-ls-colors"]).print_ls_colors);
        // `--print` is ambiguous for GNU too (both `--print-*` flags): core rejects it.
        assert!(
            command()
                .try_get_matches_from(["dircolors", "--print"])
                .is_err()
        );
        assert!(p(&["--help"]).display == Some(Display::Help));
        assert!(p(&["--version"]).display == Some(Display::Version));
    }

    /// `-h`/`-V` are invalid (GNU's optstring is `bcp` only), so clap rejects them and
    /// the core's message stands (measured: `invalid option -- 'h'`).
    #[test]
    fn short_h_and_v_are_not_accepted() {
        assert!(command().try_get_matches_from(["dircolors", "-h"]).is_err());
        assert!(command().try_get_matches_from(["dircolors", "-V"]).is_err());
    }

    /// GNU's loop reads options anywhere (`dircolors.c:429`, optstring without `+`):
    /// an option after an operand is still an option (measured: `dircolors nope -p` is
    /// the `-p`-with-operand error).
    #[test]
    fn options_are_read_anywhere() {
        assert!(p(&["nope", "-b"]).shell == Some(ShellSyntax::Bourne));
        assert!(p(&["--", "-p"]).operands == vec![OsString::from("-p")]);
    }

    /// GNU's three post-loop checks, in its order, with its texts (`dircolors.c:461-489`).
    #[test]
    fn the_post_loop_checks_carry_gnuss_texts() {
        let err = |argv: &[&str]| {
            parse(&matches_for(argv), &ctx_for(argv))
                .expect_err(&argv.join(" "))
                .message
        };
        assert_eq!(
            err(&["-b", "-p"]),
            "the options to output non shell syntax,\nand to select a shell syntax are mutually exclusive"
        );
        assert_eq!(
            err(&["--print-ls-colors", "-c"]),
            "the options to output non shell syntax,\nand to select a shell syntax are mutually exclusive"
        );
        assert_eq!(
            err(&["-p", "--print-ls-colors"]),
            "options --print-database and --print-ls-colors are mutually exclusive"
        );
        // `-p` takes no operands; only one FILE otherwise, and it is the *second* that
        // is "extra" (measured: `-c f1 f2` → `extra operand ‘f2’`).
        assert!(err(&["-p", "nope"]).contains("extra operand"));
        assert!(err(&["nope", "nope2", "nope3"]).contains("extra operand ‘nope2’"));
        // The shell-syntax check comes after both: `-b -p` is the mutual-exclusion one.
        assert_eq!(
            err(&["-b", "-p"]).lines().next().unwrap(),
            "the options to output non shell syntax,"
        );
    }

    /// `--help`/`--version` exit inside the option loop: no check runs after them
    /// (measured: `dircolors nope --help`, `dircolors -p --help` print the help, exit 0).
    #[test]
    fn help_and_version_skip_every_check() {
        assert!(p(&["nope", "--help"]).display == Some(Display::Help));
        assert!(p(&["-p", "--print-ls-colors", "--help"]).display == Some(Display::Help));
        assert!(p(&["-p", "x", "--version"]).display == Some(Display::Version));
    }

    /// Spec card §7 pitfall 1: the shell syntax comes from `$SHELL` — basename exactly
    /// `csh`/`tcsh` is C, anything else Bourne; unset or empty is an error.
    #[test]
    fn the_shell_syntax_comes_from_the_environment() {
        let with_shell = |v: Option<&str>, argv: &[&str]| {
            let mut c = ctx_for(argv);
            match v {
                Some(s) => c.env.insert(OsString::from("SHELL"), OsString::from(s)),
                None => c.env.remove(&OsString::from("SHELL")),
            };
            parse(&matches_for(argv), &c)
        };
        assert_eq!(
            with_shell(Some("/bin/tcsh"), &[]).unwrap().shell,
            Some(ShellSyntax::Csh)
        );
        assert_eq!(
            with_shell(Some("/usr/bin/csh"), &[]).unwrap().shell,
            Some(ShellSyntax::Csh)
        );
        assert_eq!(
            with_shell(Some("/bin/bash"), &[]).unwrap().shell,
            Some(ShellSyntax::Bourne)
        );
        assert_eq!(
            with_shell(Some("/bin/xcsh"), &[]).unwrap().shell,
            Some(ShellSyntax::Bourne),
            "STREQ, not suffix"
        );
        // Explicit flags win over the environment.
        assert_eq!(
            with_shell(Some("/bin/tcsh"), &["-b"]).unwrap().shell,
            Some(ShellSyntax::Bourne)
        );
        // The basename is GNU's `last_component`: trailing slashes are part of it, so
        // these name "" and are Bourne (measured, review round 1).
        assert_eq!(
            with_shell(Some("/bin/csh/"), &[]).unwrap().shell,
            Some(ShellSyntax::Bourne)
        );
        assert_eq!(
            with_shell(Some("/usr/local/bin/tcsh//"), &[])
                .unwrap()
                .shell,
            Some(ShellSyntax::Bourne)
        );
        assert_eq!(
            with_shell(Some("/"), &[]).unwrap().shell,
            Some(ShellSyntax::Bourne)
        );
        assert_eq!(
            with_shell(Some("//csh"), &[]).unwrap().shell,
            Some(ShellSyntax::Csh)
        );
        // The last of -b/-c wins (measured; upstream `test_overridable_args`).
        assert_eq!(
            with_shell(None, &["-b", "-c"]).unwrap().shell,
            Some(ShellSyntax::Csh)
        );
        assert_eq!(
            with_shell(None, &["-c", "-b"]).unwrap().shell,
            Some(ShellSyntax::Bourne)
        );
        assert_eq!(
            with_shell(None, &["-bc"]).unwrap().shell,
            Some(ShellSyntax::Csh)
        );
        assert_eq!(
            with_shell(None, &["-cb"]).unwrap().shell,
            Some(ShellSyntax::Bourne)
        );
        // Review round 1, S1: the order is the position in argv, not a rescan that stops
        // at `--` or forgets the aliases. All of these were wrong before.
        assert_eq!(
            with_shell(None, &["-b", "-c", "--", "f"]).unwrap().shell,
            Some(ShellSyntax::Csh)
        );
        assert_eq!(
            with_shell(None, &["-bc", "--", "f"]).unwrap().shell,
            Some(ShellSyntax::Csh)
        );
        assert_eq!(
            with_shell(None, &["-b", "-c", "f", "--"]).unwrap().shell,
            Some(ShellSyntax::Csh)
        );
        assert_eq!(
            with_shell(None, &["-c", "-b", "--", "-x.conf"])
                .unwrap()
                .shell,
            Some(ShellSyntax::Bourne)
        );
        // An explicit flag answers even with `$SHELL` unset (measured: GNU prints C
        // shell code, exit 0), and `-b -c -p` is still the mutual-exclusion error.
        assert_eq!(
            with_shell(None, &["-b", "-c", "--"]).unwrap().shell,
            Some(ShellSyntax::Csh)
        );
        assert!(with_shell(None, &["-b", "-c", "-p", "--"]).is_err());
        // Long options, in any spelling and any order: the *later* one wins, aliases
        // (`--sh` for `-b`) included (measured: `-c --sh` and `-c --s` are Bourne).
        assert_eq!(
            with_shell(None, &["-c", "--sh"]).unwrap().shell,
            Some(ShellSyntax::Bourne)
        );
        assert_eq!(
            with_shell(None, &["-c", "--s"]).unwrap().shell,
            Some(ShellSyntax::Bourne)
        );
        assert_eq!(
            with_shell(None, &["--sh", "-c"]).unwrap().shell,
            Some(ShellSyntax::Csh)
        );
        assert_eq!(
            with_shell(None, &["-b", "-c", "-c"]).unwrap().shell,
            Some(ShellSyntax::Csh)
        );
        // `-bp` sets a syntax and `-p` at once: GNU's mutual-exclusion error (measured).
        assert!(with_shell(None, &["-bp"]).is_err());
        // Unset or empty: the error (spec card §7 pitfall 1), exit 1, no Try line.
        let e = with_shell(None, &[]).unwrap_err();
        assert_eq!(
            e.message,
            "no SHELL environment variable, and no shell type option given"
        );
        assert_eq!(e.code, Some(1));
        assert_eq!(with_shell(Some(""), &[]).unwrap_err().message, e.message);
        // `-p` and `--print-ls-colors` never need one (measured: `-p` with SHELL unset).
        assert!(with_shell(None, &["-p"]).unwrap().print_database);
        assert!(
            with_shell(None, &["--print-ls-colors"])
                .unwrap()
                .print_ls_colors
        );
        assert!(
            with_shell(None, &["--print-ls-colors", "-"])
                .unwrap()
                .print_ls_colors
        );
    }
}
