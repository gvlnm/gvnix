use gvnix_applet_api::prelude::*;

use crate::upstream::extract_negative_modes;

// In-scope operands and flags (spec card §2): `MODE[,MODE]…` / `OCTAL-MODE`,
// `--reference=RFILE`, `-R/--recursive`, `-c/--changes`, `-v/--verbose`,
// `-f/--silent/--quiet`, `--preserve-root`/`--no-preserve-root`. Card §3: every GNU
// option is in scope, so there is nothing to refuse with `UsageError::unsupported`.
//
// `command()` starts from upstream's `uu_app()` (08 §1.1 approach 3): the same option
// ids, the same short/long spellings, `--quiet` with the `--silent` alias, the same
// help wording, `infer_long_args(true)`. It differs where GNU differs (each item is
// recorded in UPSTREAM.md):
//   * GNU's `long_options` order (`src/chmod.c:100-111`), because the core prints
//     glibc's ambiguity list in declaration order (04 §2). Measured:
//     `cargo xtask gnu-run chmod -- --r f` → `option '--r' is ambiguous; possibilities:
//     '--recursive' '--reference'`.
//   * upstream's `uucore::perms::common_args()` (which brings `-H/-L/-P`,
//     `--dereference`, `--no-dereference`) is NOT used: GNU chmod has no such option
//     (its `long_options` table above is the whole set), so they are absent rather than
//     refused.
//   * clap's automatic `-h`/`-V` are off: GNU's optstring (`chmod.c:392-393`) has no
//     `h` or `V`, so `chmod -h` is `invalid option -- 'h'` (measured).
//   * the MODE/FILE positionals are ONE positional: glibc permutes the arguments, so
//     which operand is the mode depends on whether a mode was spelled as an option
//     (`chmod -w f`), which clap cannot express. `parse()` splits them as GNU does.
//   * the mode characters of GNU's optstring (`r::w::x::X::s::t::u::g::o::a::,::+::=`
//     `::0::…::7::`) are declared as short options with an optional inline value, so
//     that the core's glibc model (04 §2) accepts `chmod -w f`, `chmod -w,-r f`, and
//     rejects `chmod -Z f` with glibc's message.

/// The option ids, as in upstream `src/uu/chmod/src/chmod.rs` (`mod options`).
mod options {
    pub const HELP: &str = "help";
    pub const CHANGES: &str = "changes";
    pub const QUIET: &str = "quiet"; // visible_alias("silent")
    pub const VERBOSE: &str = "verbose";
    pub const NO_PRESERVE_ROOT: &str = "no-preserve-root";
    pub const PRESERVE_ROOT: &str = "preserve-root";
    pub const REFERENCE: &str = "reference";
    pub const RECURSIVE: &str = "recursive";
    pub const VERSION: &str = "version";
    pub const OPERANDS: &str = "operands";
}

/// The mode letters of GNU's optstring (`chmod.c:392-393`): a `-`-headed argument
/// beginning with one of these is the MODE, not an option (`chmod -w f`). The id is
/// clap-only and never read; the letters are declared once, here.
const MODE_OPTIONS: &[(&str, char)] = &[
    ("mode-r", 'r'),
    ("mode-w", 'w'),
    ("mode-x", 'x'),
    ("mode-upper-x", 'X'),
    ("mode-s", 's'),
    ("mode-t", 't'),
    ("mode-u", 'u'),
    ("mode-g", 'g'),
    ("mode-o", 'o'),
    ("mode-a", 'a'),
    ("mode-comma", ','),
    ("mode-plus", '+'),
    ("mode-equals", '='),
    ("mode-0", '0'),
    ("mode-1", '1'),
    ("mode-2", '2'),
    ("mode-3", '3'),
    ("mode-4", '4'),
    ("mode-5", '5'),
    ("mode-6", '6'),
    ("mode-7", '7'),
];

/// The same letters as a flat list, for [`AppletImpl::INLINE_SHORT_VALUES`]
/// (`lib.rs`): the core has to know that the value of one of these shorts is the rest of
/// its word, which is how GNU reads `-w,-x` and `-u+x,-w` as one mode.
pub(crate) const MODE_LETTERS: &[char] = &mode_letters();

/// [`MODE_OPTIONS`] projected onto the letters, in table order.
const fn mode_letters() -> [char; MODE_OPTIONS.len()] {
    let mut out = ['\0'; MODE_OPTIONS.len()];
    let mut i = 0;
    while i < MODE_OPTIONS.len() {
        out[i] = MODE_OPTIONS[i].1;
        i += 1;
    }
    out
}

/// Whether `c` starts a mode argument for GNU's optstring (`chmod.c:392-393`).
pub(crate) fn is_mode_letter(c: char) -> bool {
    MODE_LETTERS.contains(&c)
}

/// GNU's `long_options` names, in table order (`chmod.c:100-111`), with whether the
/// option takes an argument. Only `--reference` does, and glibc takes its value even
/// when it begins with `-` (`--reference -w f`, measured). `src/upstream/chmod.rs` uses
/// this to know which argument a `--…` consumed.
pub(crate) const LONG_OPTIONS: &[(&str, bool)] = &[
    ("changes", false),
    ("recursive", false),
    ("no-preserve-root", false),
    ("preserve-root", false),
    ("quiet", false),
    ("reference", true),
    ("silent", false),
    ("verbose", false),
    ("help", false),
    ("version", false),
];

#[derive(Clone, Debug)]
pub struct ChmodArgs {
    /// The mode specification as the user wrote it, joined as GNU joins several
    /// option-shaped ones (`chmod -w -r f` is the mode `-w,-r`). `None` with
    /// `--reference`.
    pub mode: Option<String>,
    /// The FILE operands, in GNU's order.
    pub operands: Vec<OsString>,
    /// `--reference=RFILE`, as named.
    pub reference: Option<OsString>,
    pub recursive: bool,
    /// `-c`: report only the files whose mode changed.
    pub changes: bool,
    /// `-v`: report every file processed.
    pub verbose: bool,
    /// `-f`: suppress the error messages (not the `-v` lines, not the exit status).
    pub silent: bool,
    /// `--preserve-root` (only meaningful with `-R`; `--no-preserve-root` is the default).
    pub preserve_root: bool,
    /// `--no-preserve-root` was given (not merely left unset): with `-R` it is the
    /// card's §5 row 3 (`chmod.recursive_root`).
    pub no_preserve_root: bool,
    /// Set when the mode was spelled as an option (`chmod -w f`): GNU then diagnoses a
    /// mode whose effect the umask curtailed (`chmod.c:379-381`, `diagnose_surprises`).
    pub diagnose_surprises: bool,
}

pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("chmod")
        .version(<crate::Chmod as AppletImpl>::META.version)
        .about(
            "Change the mode of each FILE to MODE.\n\
             With --reference, change the mode of each FILE to that of RFILE.",
        )
        .override_usage(
            "chmod [OPTION]... MODE[,MODE]... FILE...\n  \
             or:  chmod [OPTION]... OCTAL-MODE FILE...\n  \
             or:  chmod [OPTION]... --reference=RFILE FILE...",
        )
        .after_help("Each MODE is of the form '[ugoa]*([-+=]([rwxXst]*|[ugo]))+|[-+=][0-7]+'.")
        .disable_help_flag(true)
        .disable_version_flag(true)
        // GNU accepts a repeated option (`chmod -f -f f`, `-v -v`); upstream uses the
        // same clap setting.
        .args_override_self(true)
        .infer_long_args(true)
        // GNU's `long_options` order, so glibc's ambiguity list matches (04 §2).
        .arg(
            Arg::new(CHANGES)
                .short('c')
                .long(CHANGES)
                .action(ArgAction::SetTrue)
                .help("like verbose but report only when a change is made"),
        )
        .arg(
            Arg::new(RECURSIVE)
                .short('R')
                .long(RECURSIVE)
                .action(ArgAction::SetTrue)
                .help("change files and directories recursively"),
        )
        .arg(
            Arg::new(NO_PRESERVE_ROOT)
                .long(NO_PRESERVE_ROOT)
                .action(ArgAction::SetTrue)
                .help("do not treat '/' specially (the default)"),
        )
        .arg(
            Arg::new(PRESERVE_ROOT)
                .long(PRESERVE_ROOT)
                .action(ArgAction::SetTrue)
                .help("fail to operate recursively on '/'"),
        )
        .arg(
            Arg::new(QUIET)
                .short('f')
                .long(QUIET)
                .visible_alias("silent")
                .action(ArgAction::SetTrue)
                .help("suppress most error messages"),
        )
        .arg(
            Arg::new(REFERENCE)
                .long(REFERENCE)
                .value_name("RFILE")
                // glibc takes the next word as the value of a `required_argument`
                // long option whatever it looks like: `chmod --reference -w f` makes
                // `-w` RFILE (measured: `failed to get attributes of ‘-w’`).
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString))
                .help(
                    "use RFILE's mode instead of specifying MODE values.\n\
                     RFILE is always dereferenced if a symbolic link.",
                ),
        )
        .arg(
            Arg::new(VERBOSE)
                .short('v')
                .long(VERBOSE)
                .action(ArgAction::SetTrue)
                .help("output a diagnostic for every file processed"),
        )
        .arg(
            Arg::new(HELP)
                .long(HELP)
                .action(ArgAction::Help)
                .help("display this help and exit"),
        )
        .arg(
            Arg::new(VERSION)
                .long(VERSION)
                .action(ArgAction::Version)
                .help("output version information and exit"),
        )
        // The mode-shaped short options of GNU's optstring. Their *value* is never read
        // (the mode comes from the whole argument, as in GNU), only the fact that the
        // argument is an option and where it stands. `require_equals` keeps glibc's
        // rule that an optional value is the rest of the cluster, never the next word.
        .args(MODE_OPTIONS.iter().map(|(id, c)| {
            Arg::new(*id)
                .short(*c)
                .action(ArgAction::Set)
                .num_args(0..=1)
                .require_equals(true)
                .hide(true)
                .value_parser(value_parser!(OsString))
        }))
        .arg(
            Arg::new(OPERANDS)
                .action(ArgAction::Append)
                .num_args(0..)
                .value_parser(value_parser!(OsString)),
        )
}

/// `invalid mode: ‘x’` + the Try line, exit 1 (`chmod.c:549-552`: `error (0, 0, …)`
/// then `usage (EXIT_FAILURE)`). The bytes are quoted as GNU quotes them, so a mode
/// that is not valid UTF-8 still shows what was typed.
fn mode_error(spec: &OsStr) -> UsageError {
    UsageError::new(format!(
        "invalid mode: {}",
        quote_name(spec, QuoteStyle::Locale)
    ))
}

/// `chmod: missing operand` / `chmod: missing operand after ‘x’` + the Try line, exit 1
/// (`chmod.c:529-536`). The second form names the last operand when one was given as a
/// positional; the first when the mode came from an option or from `--reference`.
fn missing_operand(after: Option<&OsStr>) -> UsageError {
    match after {
        None => UsageError::new("missing operand"),
        Some(a) => UsageError::new(format!(
            "missing operand after {}",
            quote_name(a, QuoteStyle::Locale)
        )),
    }
}

pub fn parse(m: &ArgMatches, c: &ParseCtx) -> Result<ChmodArgs, UsageError> {
    use options::*;
    let operands: Vec<OsString> = m
        .get_many::<OsString>(OPERANDS)
        .map(|v| v.cloned().collect())
        .unwrap_or_default();
    let reference = m.get_one::<OsString>(REFERENCE).cloned();
    // What a glibc walk of the same arguments decided (upstream's option scan): the
    // mode spelled as options, and which of the settings GNU writes from more than one
    // option came last.
    let opts = extract_negative_modes(&c.args);
    let opt_mode = &opts.mode;

    let (mode, files) = match (&reference, &opt_mode) {
        // `chmod.c:516-527`: with `--reference` no operand is the mode, and a mode
        // written as an option is an error.
        (Some(_), Some(_)) => {
            return Err(UsageError::new(
                "cannot combine mode and --reference options",
            ));
        }
        (Some(_), None) => (None, operands),
        (None, Some(spec)) => (Some(OsString::from(spec)), operands),
        (None, None) => {
            // The first operand is the mode; GNU checks for the missing one first, with
            // its two messages.
            let Some((first, rest)) = operands.split_first() else {
                return Err(missing_operand(None));
            };
            (Some(first.clone()), rest.to_vec())
        }
    };
    if files.is_empty() {
        // `mode != argv[optind - 1]` in chmod.c:530: a mode that came from an option,
        // or from `--reference`, is the plain message; one that was the only operand
        // names it.
        return Err(missing_operand(if opt_mode.is_some() {
            None
        } else {
            mode.as_deref()
        }));
    }

    // The mode is compiled here, as GNU compiles it before touching a file
    // (`chmod.c:546-553`), so that a bad mode changes nothing. Only the syntax is
    // checked: its value needs each file's own mode and the run's umask.
    let mode = match mode {
        None => None,
        // The base does not matter for a syntax check: a regular file with no bits set
        // is the least permissive one. A mode with bytes that are not UTF-8 is not one.
        Some(os) => match os.to_str() {
            Some(s) if parse_gnu_mode(s, 0o100_000, 0).is_ok() => Some(s.to_owned()),
            _ => return Err(mode_error(&os)),
        },
    };

    // glibc's `--preserve-root`/`--no-preserve-root` write the same variable, last one
    // wins (`chmod.c:417-423`).
    let no_preserve_root = m.get_flag(NO_PRESERVE_ROOT);
    let preserve_root = opts
        .preserve_root
        .unwrap_or(m.get_flag(PRESERVE_ROOT) && !no_preserve_root);
    // `-c` and `-v` write GNU's single `verbosity` variable the same way: the last one
    // of them is the level (`chmod.c:432-437`).
    let (changes, verbose) = match opts.verbosity {
        Some('c') => (true, false),
        Some('v') => (false, true),
        _ => (
            m.get_flag(CHANGES) && !m.get_flag(VERBOSE),
            m.get_flag(VERBOSE),
        ),
    };

    Ok(ChmodArgs {
        mode,
        operands: files,
        reference,
        recursive: m.get_flag(RECURSIVE),
        changes,
        verbose,
        silent: m.get_flag(QUIET),
        preserve_root,
        no_preserve_root,
        diagnose_surprises: opt_mode.is_some(),
    })
}

#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "chmod".into(),
        args: args.iter().map(OsString::from).collect(),
        ..Default::default()
    }
}

#[cfg(test)]
pub(crate) fn matches_for(args: &[&str]) -> ArgMatches {
    command()
        .try_get_matches_from(std::iter::once("chmod").chain(args.iter().copied()))
        .unwrap_or_else(|e| panic!("clap must accept {args:?}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> ChmodArgs {
        parse(&matches_for(args), &ctx_for(args)).expect("parse")
    }

    fn err(args: &[&str]) -> UsageError {
        parse(&matches_for(args), &ctx_for(args)).expect_err("usage error")
    }

    /// G3 item 1: every in-scope flag alone, in a cluster, long, with `=`, abbreviated.
    #[test]
    fn the_in_scope_flags() {
        let a = p(&["755", "f"]);
        assert_eq!(a.mode.as_deref(), Some("755"));
        assert_eq!(a.operands, [OsString::from("f")]);
        assert!(!a.recursive && !a.changes && !a.verbose && !a.silent && !a.preserve_root);
        assert!(p(&["-R", "755", "f"]).recursive);
        assert!(p(&["--recursive", "755", "f"]).recursive);
        assert!(p(&["--recur", "755", "f"]).recursive, "abbreviation");
        assert!(p(&["-c", "755", "f"]).changes);
        assert!(p(&["--changes", "755", "f"]).changes);
        assert!(p(&["-v", "755", "f"]).verbose);
        assert!(p(&["--verbose", "755", "f"]).verbose);
        assert!(p(&["-f", "755", "f"]).silent);
        assert!(p(&["--silent", "755", "f"]).silent);
        assert!(p(&["--quiet", "755", "f"]).silent);
        assert!(p(&["-R", "--preserve-root", "755", "/"]).preserve_root);
        assert!(p(&["-R", "--preserve", "755", "/"]).preserve_root);
        assert_eq!(
            p(&["--reference=ref", "f"]).reference,
            Some(OsString::from("ref")),
            "long option with `=`"
        );
        assert_eq!(
            p(&["--reference", "ref", "f"]).reference,
            Some(OsString::from("ref")),
            "long option with a separate value"
        );
        assert_eq!(
            p(&["--ref", "ref", "f"]).reference,
            Some(OsString::from("ref")),
            "abbreviated value-taking option takes the next word"
        );
    }

    #[test]
    fn combined_short_flags_and_repetition() {
        let a = p(&["-Rvc", "755", "f"]);
        assert!(a.recursive && a.changes && !a.verbose, "`-c` came last");
        let a = p(&["-Rcv", "755", "f"]);
        assert!(a.recursive && a.verbose && !a.changes, "`-v` came last");
        let a = p(&["-vf", "755", "f"]);
        assert!(a.verbose && a.silent);
        // a repeated flag is one flag (`test_quiet_n_verbose_used_multiple_times`)
        let a = p(&["-v", "--verbose", "-f", "--quiet", "755", "f"]);
        assert!(a.verbose && a.silent);
        // `--preserve-root` then `--no-preserve-root`: the last one wins, as in glibc
        assert!(!p(&["-R", "--preserve-root", "--no-p", "755", "/"]).preserve_root);
        assert!(p(&["-R", "--no-p", "--preserve-root", "755", "/"]).preserve_root);
        let a = p(&["-R", "--no-preserve-root", "755", "/"]);
        assert!(a.no_preserve_root && !a.preserve_root);
        let a = p(&["-R", "755", "/"]);
        assert!(
            !a.no_preserve_root && !a.preserve_root,
            "the default needs no flag"
        );
    }

    #[test]
    fn the_mode_shaped_options_are_gnus() {
        // `chmod -w f`: the whole argument is the mode, and the file list follows.
        for args in [
            vec!["-w", "f"],
            vec!["-rwx", "f"],
            vec!["-u+x", "f"],
            vec!["=+r", "-w", "f"], // only the `-w` is an option
        ] {
            let a = p(&args);
            assert!(a.diagnose_surprises, "{args:?}");
        }
        assert_eq!(p(&["-w", "f"]).mode.as_deref(), Some("-w"));
        assert_eq!(p(&["-rwx", "f"]).mode.as_deref(), Some("-rwx"));
        // several are joined with a comma, in order (`chmod.c:435-449`)
        assert_eq!(p(&["-w", "-r", "f"]).mode.as_deref(), Some("-w,-r"));
        assert_eq!(p(&["-w", "x", "-r"]).mode.as_deref(), Some("-w,-r"));
        // A cluster of real flags followed by a mode letter is one mode, and GNU
        // rejects it as a mode: the whole argument is taken (`chmod.c:437`,
        // `arg = argv[optind - 1]`; measured: `invalid mode: ‘-a+w’`).
        for (args, want) in [
            (vec!["-a+w", "f"], "invalid mode: ‘-a+w’"),
            (vec!["-Rv755", "f"], "invalid mode: ‘-Rv755’"),
        ] {
            let e = err(&args);
            assert_eq!(e.message, want, "{args:?}");
            assert!(e.hint, "{args:?}");
        }
        // the flags of the cluster are still flags for the option table
        let a = p(&["-Rv", "-w", "f"]);
        assert!(a.recursive && a.verbose);
        assert_eq!(a.mode.as_deref(), Some("-w"));
    }

    /// GNU's `[-+=][0-7]+` mode form — the one its own `--help` line documents. The core
    /// parses it since api-0.55 (`gnu::mode::an_operator_with_an_octal_mask_is_gnus`,
    /// measured against `/usr/bin/chmod`), so what is pinned here is the whole path through
    /// this applet: such an argument is read as a mode and not as an unknown option (like
    /// `chmod -w f`), and it means what the reference's means — measured, `umask 022` on
    /// `664`: `-7` gives 660, `+7` on 660 gives 667, `-0` changes nothing, `=7` on 644
    /// gives 007, and `u+7`, `+7r`, `+7+1` are `invalid mode: …`.
    #[test]
    fn the_octal_mode_form_is_gnus() {
        for spec in ["-0", "+0", "-7", "+7", "=7", "+1", "+0755", "-0700"] {
            let a = p(&[spec, "f"]);
            assert_eq!(a.mode.as_deref(), Some(spec), "{spec:?}");
            assert_eq!(a.operands, [OsString::from("f")], "{spec:?}");
        }
        // the answers of the reference, and its refusals
        for (base, spec, want) in [
            (0o664, "-7", 0o660),
            (0o660, "+7", 0o667), // the umask does not apply to an octal mask
            (0o667, "-0", 0o667),
            (0o644, "=7", 0o007),
            (0o644, "+0755", 0o755),
        ] {
            assert_eq!(
                parse_gnu_mode(spec, 0o100_000 | base, 0o022),
                Ok(want),
                "{base:o} {spec}"
            );
        }
        for bad in ["u+7", "+7r", "+7+1"] {
            // `parse()` compiles the specification before anything is touched, so the
            // refusal is the usage error GNU prints, with the same text.
            let e = err(&[bad, "f"]);
            assert_eq!(e.message, format!("invalid mode: ‘{bad}’"), "{bad:?}");
            assert!(e.hint, "{bad:?}");
            assert_eq!(
                parse_gnu_mode(bad, 0o100_000 | 0o644, 0o022),
                Err(GnuParseError::Invalid),
                "{bad:?}"
            );
        }
        assert!(is_mode_letter('7') && is_mode_letter('0'));
        // the option table and the inline-value list are the same letters, in the same
        // order: `command()` declares a short for each of them, and the core rewrites a
        // cluster for each of them.
        assert_eq!(
            MODE_LETTERS,
            MODE_OPTIONS.iter().map(|(_, c)| *c).collect::<Vec<char>>(),
            "one list of mode letters"
        );
        assert_eq!(
            crate::upstream::extract_negative_modes(&[OsString::from("-7"), OsString::from("f")])
                .mode
                .as_deref(),
            Some("-7")
        );
    }

    #[test]
    fn a_double_dash_makes_the_mode_an_operand() {
        let a = p(&["--", "-w", "f"]);
        assert_eq!(a.mode.as_deref(), Some("-w"));
        assert_eq!(a.operands, [OsString::from("f")]);
        assert!(!a.diagnose_surprises, "GNU does not diagnose after `--`");
        // the first `--` is glibc's, the rest are operands (the upstream matrix)
        let a = p(&["--", "--", "-w", "f"]);
        assert_eq!(a.mode.as_deref(), Some("--"));
        assert_eq!(a.operands, [OsString::from("-w"), OsString::from("f")]);
        // options before `--` are still options
        let a = p(&["-R", "--", "-w", "f"]);
        assert!(a.recursive);
        assert_eq!(a.mode.as_deref(), Some("-w"));
    }

    /// The operand split GNU's permutation produces: an option-shaped mode means every
    /// operand is a file (`chmod 644 -w` changes the file named `644`).
    #[test]
    fn operands_after_an_option_mode_are_files() {
        let a = p(&["644", "-w"]);
        assert_eq!(a.mode.as_deref(), Some("-w"));
        assert_eq!(a.operands, [OsString::from("644")]);
        let a = p(&["f", "-w"]);
        assert_eq!(a.operands, [OsString::from("f")]);
        let a = p(&["-w", "--", "-w", "f"]);
        assert_eq!(a.operands, [OsString::from("-w"), OsString::from("f")]);
    }

    #[test]
    fn several_operands_in_order() {
        let a = p(&["755", "one", "two three", "./-x", "d/e"]);
        assert_eq!(a.mode.as_deref(), Some("755"));
        assert_eq!(
            a.operands,
            [
                OsString::from("one"),
                OsString::from("two three"),
                OsString::from("./-x"),
                OsString::from("d/e"),
            ]
        );
        // a name with invalid UTF-8 is an operand like any other
        use gvnix_applet_api::prelude::bstr::ByteSlice;
        let os = b"f/\xff".to_os_str().expect("os bytes").to_os_string();
        let m = command()
            .try_get_matches_from(["chmod".as_ref(), "755".as_ref(), os.as_os_str()])
            .expect("clap takes any bytes as an operand");
        let a = parse(&m, &ctx_for(&[])).expect("parse");
        assert_eq!(a.operands, [os]);
    }

    /// Both of GNU's missing-operand messages (`chmod.c:529-536`), exit 1 + Try line.
    #[test]
    fn missing_operands() {
        for args in [
            &[][..],
            &["-R"][..],
            &["--"][..],
            &["-v", "-w"][..],
            &["-w"][..],
        ] {
            let e = err(args);
            assert_eq!(e.message, "missing operand", "{args:?}");
            assert!(e.hint, "{args:?}");
            assert_eq!(e.code, None, "chmod's usage exit is USAGE_EXIT (1)");
        }
        for args in [
            &["755"][..],
            &["--", "755"][..],
            &["755", "--"][..],
            &["u+x"][..],
        ] {
            let want = args
                .iter()
                .filter(|a| **a != "--")
                .next_back()
                .copied()
                .unwrap_or("");
            let e = err(args);
            assert_eq!(
                e.message,
                format!("missing operand after ‘{want}’"),
                "{args:?}"
            );
            assert!(e.hint, "{args:?}");
        }
    }

    #[test]
    fn bad_modes_are_gnus_invalid_mode() {
        for spec in [
            "", "999", "17777", "u+x,", ",u+x", "bogus", "a+q", "u+x ", "0758", "8", "u+gr",
            "ug,+x",
        ] {
            let e = err(&[spec, "f"]);
            assert_eq!(e.message, format!("invalid mode: ‘{spec}’"), "{spec:?}");
            assert!(e.hint, "GNU follows it with usage()");
        }
        // an option-shaped mode is checked the same way (`-Rv755` is not a mode)
        assert_eq!(
            err(&["-Rv755", "f"]).message,
            "invalid mode: ‘-Rv755’",
            "measured"
        );
        // a mode with bytes that are not UTF-8 is not a mode; the message carries them
        use gvnix_applet_api::prelude::bstr::ByteSlice;
        let os = b"u+\xff".to_os_str().expect("os bytes").to_os_string();
        let m = command()
            .try_get_matches_from(["chmod".as_ref(), os.as_os_str(), "f".as_ref()])
            .expect("clap takes any bytes as an operand");
        let e = parse(&m, &ctx_for(&[])).expect_err("invalid mode");
        assert_eq!(e.message, "invalid mode: ‘u+\\377’");
    }

    #[test]
    fn mode_and_reference_do_not_combine() {
        // measured: `chmod: cannot combine mode and --reference options` + Try line
        for args in [
            vec!["--reference", "r", "-w", "f"],
            vec!["-w", "--reference=r", "f"],
        ] {
            let e = err(&args);
            assert_eq!(e.message, "cannot combine mode and --reference options");
            assert!(e.hint);
        }
        // with `--reference`, no operand is taken as the mode
        let a = p(&["--reference", "r", "f"]);
        assert_eq!(a.mode, None);
        assert_eq!(a.operands, [OsString::from("f")]);
        let a = p(&["--reference", "r", "f", "g"]);
        assert_eq!(a.operands, [OsString::from("f"), OsString::from("g")]);
    }

    /// `--reference`'s value is an option value, never a mode or an operand:
    /// `chmod --reference -w f` reads RFILE as `-w` (measured: `failed to get
    /// attributes of ‘-w’`).
    #[test]
    fn a_reference_value_is_not_a_mode() {
        let a = p(&["--reference", "-w", "f"]);
        assert_eq!(a.reference, Some(OsString::from("-w")));
        assert_eq!(a.operands, [OsString::from("f")]);
        assert!(!a.diagnose_surprises);
        let a = p(&["--reference=-w", "f"]);
        assert_eq!(a.reference, Some(OsString::from("-w")));
        assert!(!a.diagnose_surprises);
    }

    /// The options `--help` lists (G11): every in-scope one, with GNU's spellings.
    #[test]
    fn help_lists_every_option() {
        let h = command().render_help().to_string();
        for want in [
            "-c, --changes",
            "-R, --recursive",
            "--no-preserve-root",
            "--preserve-root",
            "--silent",
            "--quiet",
            "--reference <RFILE>",
            "-v, --verbose",
            "--help",
            "--version",
        ] {
            assert!(h.contains(want), "help must show {want:?}:\n{h}");
        }
    }
}
