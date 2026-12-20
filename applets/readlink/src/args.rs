use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2) — every option GNU 9.4 has, and no others. Starting point
// is upstream's `uu_app()` (`vendor/uutils-coreutils/src/uu/readlink/src/readlink.rs:53-117`),
// with the arguments declared in GNU's `longopts` order (src/readlink.c:41-48) because the
// core's usage check lists ambiguous possibilities in definition order (04 §2):
//
//   -f/--canonicalize, -e/--canonicalize-existing, -m/--canonicalize-missing,
//   -n/--no-newline, -q/--quiet, -s/--silent, -v/--verbose, -z/--zero, --help, --version
//
// `-s` is `--silent` here. uutils keeps `--silent` for it too; `--strip` is a `realpath`
// option, not a `readlink` one — `cargo xtask gnu-run readlink -- --strip x` is
// `unrecognized option '--strip'`.
//
// GNU's optstring is `"efmnqsvz"` (src/readlink.c:109): no `+`, so options are recognised
// anywhere, including after an operand (`readlink l -z` sets `-z`), and an option-looking
// operand is an option. So no `trailing_var_arg`, like `realpath` and unlike `basename`.
//
// GNU has no short `-h`/`-V` (`cargo xtask gnu-run readlink -- -h` is
// `invalid option -- 'h'`), so clap's automatic help/version flags are disabled and
// `--help`/`--version` are ordinary `SetTrue` flags with the ids `help`/`version`; 04 §2:
// the core ends option processing at the first of those, as glibc's option loop does.

/// The option ids, taken from upstream (`readlink.rs:26-35`, `OPT_*`) so `command()` and
/// `parse()` read as upstream's. `HELP`/`VERSION` are ours: upstream gets those from clap.
mod options {
    pub const CANONICALIZE: &str = "canonicalize";
    pub const CANONICALIZE_EXISTING: &str = "canonicalize-existing";
    pub const CANONICALIZE_MISSING: &str = "canonicalize-missing";
    pub const NO_NEWLINE: &str = "no-newline";
    pub const QUIET: &str = "quiet";
    pub const SILENT: &str = "silent";
    pub const VERBOSE: &str = "verbose";
    pub const ZERO: &str = "zero";
    pub const FILES: &str = "files";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

/// What a `--help`/`--version` option asks for: glibc prints it inside the option loop and
/// exits (src/readlink.c:135-136), before the missing-operand check at line 142.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// The validated arguments. `can_mode` is GNU's `can_mode` word (`int can_mode = -1`,
/// src/readlink.c:96): `None` is `-1` — print the link's own target — and a `Some(mode)` is
/// which of the three existence modes the last `-f`/`-e`/`-m` asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadlinkArgs {
    /// The FILE operands, in order (src/readlink.c:155 iterates `argv[optind..]`).
    pub files: Vec<OsString>,
    /// `None` = `areadlink_with_size (fname, 63)`; `Some` = `canonicalize_filename_mode`.
    pub can_mode: Option<CanonMode>,
    /// `-n`: print no terminator (src/readlink.c:122-124). With more than one operand GNU
    /// warns and ignores it (src/readlink.c:148-153), which `run()` applies.
    pub no_newline: bool,
    /// `-v`: report the errors GNU otherwise hides (src/readlink.c:129-131).
    pub verbose: bool,
    /// `-z`: NUL-terminated output (src/readlink.c:132-134).
    pub zero: bool,
    /// Set instead when `--help`/`--version` was the option acted on.
    pub display: Option<Display>,
}

// upstream: src/uu/readlink/src/readlink.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`uu_app`), adapted: the arguments are declared in GNU's `longopts` order, `--help` and
// `--version` are `SetTrue` flags with the ids `help`/`version` rather than clap's built-ins
// (GNU has no `-h`/`-V`), there is no clap `conflicts_with_all`/`overrides_with_all` (GNU
// applies `-f`/`-e`/`-m` and `-q`/`-s`/`-v` in command-line order, which `parse()` replays),
// no `ArgAction::Append`-style grouping of the modes, and GNU's English help text instead of
// `translate!(…)`. Kept from upstream: `infer_long_args(true)`, the option ids, and
// `ValueHint::AnyPath` on the operands. Upstream's `.required(true)` on the operand is not
// copied: an absent operand is GNU's own "missing operand" message (src/readlink.c:144), not
// clap's, and the core prints it from `parse()`.
pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("readlink")
        .about("Print value of a symbolic link or canonical file name")
        .override_usage("readlink [OPTION]... FILE...")
        // as `realpath` does: the usage line first, then the description, as GNU prints them
        .help_template("{usage-heading} {usage}\n\n{about-with-newline}\n{options}\n{after-help}")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .args_override_self(true)
        .infer_long_args(true)
        .arg(
            Arg::new(CANONICALIZE)
                .short('f')
                .long(CANONICALIZE)
                .display_order(1)
                .help(
                    "canonicalize by following every symlink in every component;\n\
                       all but the last component must exist",
                )
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(CANONICALIZE_EXISTING)
                .short('e')
                .long(CANONICALIZE_EXISTING)
                .display_order(2)
                .help(
                    "canonicalize by following every symlink in every component;\n\
                       all components must exist",
                )
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(CANONICALIZE_MISSING)
                .short('m')
                .long(CANONICALIZE_MISSING)
                .display_order(3)
                .help(
                    "canonicalize by following every symlink in every component,\n\
                       without requirements on components existence",
                )
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(NO_NEWLINE)
                .short('n')
                .long(NO_NEWLINE)
                .display_order(4)
                .help("do not output the trailing delimiter")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(QUIET)
                .short('q')
                .long(QUIET)
                .display_order(5)
                .help("suppress most error messages (on by default)")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(SILENT)
                .short('s')
                .long(SILENT)
                .display_order(6)
                .help("suppress most error messages (on by default)")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(VERBOSE)
                .short('v')
                .long(VERBOSE)
                .display_order(7)
                .help("report error messages")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(ZERO)
                .short('z')
                .long(ZERO)
                .display_order(8)
                .help("end each output line with NUL, not newline")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(HELP)
                .long(HELP)
                .display_order(9)
                .action(ArgAction::SetTrue)
                .help("display this help and exit"),
        )
        .arg(
            Arg::new(VERSION)
                .long(VERSION)
                .display_order(10)
                .action(ArgAction::SetTrue)
                .help("output version information and exit"),
        )
        .arg(
            Arg::new(FILES)
                .action(ArgAction::Append)
                .value_hint(clap::ValueHint::AnyPath)
                .value_parser(value_parser!(OsString)),
        )
        .after_help(
            "Examples:\n  \
             readlink l                -> the target of the symlink l, as stored\n  \
             readlink -f l             -> the canonical file name of l\n  \
             readlink -m a/../b/./c    -> a canonical name that need not exist\n  \
             readlink -n l             -> the target with no trailing newline",
        )
}

/// The text of `readlink --help` (stdout, exit 0). G11 asks for every in-scope option to be
/// listed, not for GNU's bytes; the wording follows GNU's option rows (readlink.c:64-84).
pub fn help_text() -> String {
    command().render_help().to_string()
}

/// The text of `readlink --version` (stdout, exit 0). GNU prints its package and copyright;
/// gvnix names itself, as the other applets do.
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Readlink as gvnix_applet_api::AppletImpl>::META)
}

// upstream: src/uu/readlink/src/readlink.rs (`uumain`, lines 37-51), adapted: the option
// reading is glibc's option loop in argv order (upstream asks clap for each flag and picks
// `canonicalize`/`silent` by hand), the result goes into `ReadlinkArgs` instead of locals,
// and the canonicalization and output happen in `run.rs`.
pub fn parse(m: &ArgMatches, _: &ParseCtx) -> Result<ReadlinkArgs, UsageError> {
    use options::*;
    // glibc prints `--help`/`--version` from inside the option loop and exits
    // (readlink.c:135-136), so they win over the missing-operand error (line 142) and over
    // anything that follows them; since api-0.4 the core ends option processing there too.
    let display = if m.get_flag(HELP) {
        Some(Display::Help)
    } else if m.get_flag(VERSION) {
        Some(Display::Version)
    } else {
        None
    };
    if let Some(d) = display {
        return Ok(ReadlinkArgs {
            files: Vec::new(),
            can_mode: None,
            no_newline: false,
            verbose: false,
            zero: false,
            display: Some(d),
        });
    }
    // Every option error (`invalid option -- 'x'`, `unrecognized option '--foo'`,
    // `option '--c' is ambiguous; possibilities: …`, `option '--quiet' doesn't allow an
    // argument`) was reported by the core before clap ran (04 §2). What is left here is
    // GNU's own operand check (readlink.c:142-146):
    //   if (optind >= argc) { error (0, 0, "missing operand"); usage (EXIT_FAILURE); }
    let files: Vec<OsString> = m
        .get_many::<OsString>(FILES)
        .map(|v| v.cloned().collect())
        .unwrap_or_default();
    if files.is_empty() {
        return Err(UsageError::new("missing operand"));
    }

    // `-f`/`-e`/`-m` each *assign* `can_mode` (readlink.c:113-121) and `-q`/`-s`/`-v` each
    // assign `verbose` (lines 125-131), so the last occurrence of each group wins. The
    // occurrences come back with their positions in the argument vector
    // (`m.indices_of` + `value_source`), the way `realpath` replays its option loop.
    let mut events: Vec<(usize, char)> = Vec::new();
    for (id, flag) in [
        (CANONICALIZE, 'f'),
        (CANONICALIZE_EXISTING, 'e'),
        (CANONICALIZE_MISSING, 'm'),
        (QUIET, 'q'),
        (SILENT, 's'),
        (VERBOSE, 'v'),
    ] {
        // an id that was never given has a `DefaultValue` source and an index of its own
        // (clap reports one per argument), so only command-line occurrences count
        if m.value_source(id) != Some(clap::parser::ValueSource::CommandLine) {
            continue;
        }
        if let Some(idx) = m.indices_of(id) {
            events.extend(idx.zip(std::iter::repeat(flag)));
        }
    }
    events.sort_by_key(|e| e.0);
    let mut can_mode = None;
    let mut verbose = false;
    for (_, c) in events {
        match c {
            // can_mode = CAN_ALL_BUT_LAST (readlink.c:116-118)
            'f' => can_mode = Some(CanonMode::AllButLast),
            // can_mode = CAN_EXISTING (readlink.c:113-115)
            'e' => can_mode = Some(CanonMode::Existing),
            // can_mode = CAN_MISSING (readlink.c:119-121)
            'm' => can_mode = Some(CanonMode::Missing),
            // verbose = false (readlink.c:125-128)
            'q' | 's' => verbose = false,
            // verbose = true (readlink.c:129-131)
            _ => verbose = true,
        }
    }
    Ok(ReadlinkArgs {
        files,
        can_mode,
        // `no_newline = true` (readlink.c:122-124) and `use_nuls = true` (132-134): neither
        // option has an off form, so a later one cannot undo an earlier one.
        no_newline: m.get_flag(NO_NEWLINE),
        verbose,
        zero: m.get_flag(ZERO),
        display: None,
    })
}

/// What the core hands `parse()`: the arguments of this invocation (04 §8). `parse()` does
/// not read them; every option in what it is given is already validated. The tests build a
/// `ParseCtx` the way the core does.
#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "readlink".into(),
        args: args.iter().map(OsString::from).collect(),
        ..Default::default()
    }
}

/// The matches the core would hand `parse()` for a vector it accepts — its own check, then
/// clap (04 §2). Vectors the core *rejects* are not reachable this way, so the usage errors
/// they produce are tested through `gvnix_applet_api::testing::run`, which runs the check.
#[cfg(test)]
pub(crate) fn matches_for(args: &[&str]) -> ArgMatches {
    command()
        .try_get_matches_from(std::iter::once("readlink").chain(args.iter().copied()))
        .unwrap_or_else(|e| panic!("clap must accept {args:?}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> ReadlinkArgs {
        parse(&matches_for(args), &ctx_for(args)).expect("parse")
    }

    fn err(args: &[&str]) -> UsageError {
        parse(&matches_for(args), &ctx_for(args)).expect_err("usage error")
    }

    /// A whole in-process invocation: the core's option check, then clap, then `parse()`
    /// and `run()` (04 §2).
    fn r(args: &[&str]) -> gvnix_applet_api::testing::RunOutput {
        gvnix_applet_api::testing::run::<crate::Readlink>(args, b"")
    }

    fn files(args: &[&str]) -> Vec<String> {
        p(args)
            .files
            .iter()
            .map(|f| f.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn operands_are_kept_in_order() {
        assert_eq!(files(&["a"]), ["a"]);
        assert_eq!(files(&["a", "b", "c"]), ["a", "b", "c"]);
        // an empty operand and a `-` operand are names like any other (GNU: ENOENT for the
        // first, `readlink -` for the second); the first `--` ends options
        assert_eq!(files(&["", "-", "--", "--"]), ["", "-", "--"]);
        // no canonicalization option is `can_mode = -1` (readlink.c:96)
        assert_eq!(p(&["x"]).can_mode, None);
        assert!(!p(&["x"]).no_newline);
        assert!(!p(&["x"]).verbose);
        assert!(!p(&["x"]).zero);
    }

    /// G3 item 1: `-f`/`-e`/`-m`, alone, abbreviated, repeated, and in every order.
    #[test]
    fn canonicalization_modes_in_every_form_gnu_allows() {
        // `--c` and `--canonicaliz` are not here: glibc finds three possibilities for them
        // and reports the ambiguity (see `option_errors_are_gnu_words_at_run_level`).
        for f in ["-f", "--canonicalize"] {
            assert_eq!(p(&[f, "x"]).can_mode, Some(CanonMode::AllButLast), "{f}");
        }
        for f in [
            "-e",
            "--canonicalize-existing",
            "--canonicalize-e",
            "--canonicalize-ex",
        ] {
            assert_eq!(p(&[f, "x"]).can_mode, Some(CanonMode::Existing), "{f}");
        }
        for f in [
            "-m",
            "--canonicalize-missing",
            "--canonicalize-m",
            "--canonicalize-mis",
        ] {
            assert_eq!(p(&[f, "x"]).can_mode, Some(CanonMode::Missing), "{f}");
        }
        // each option assigns `can_mode`, so the last one in the argument vector wins
        // (readlink.c:113-121) — including inside a cluster
        for (args, want) in [
            (vec!["-f", "-e", "x"], CanonMode::Existing),
            (vec!["-e", "-f", "x"], CanonMode::AllButLast),
            (vec!["-e", "-m", "x"], CanonMode::Missing),
            (vec!["-m", "-e", "x"], CanonMode::Existing),
            (vec!["-f", "-m", "x"], CanonMode::Missing),
            (vec!["-m", "-f", "x"], CanonMode::AllButLast),
            (vec!["-fm", "x"], CanonMode::Missing),
            (vec!["-mf", "x"], CanonMode::AllButLast),
            (vec!["-em", "x"], CanonMode::Missing),
            (vec!["-me", "x"], CanonMode::Existing),
            (vec!["-fme", "x"], CanonMode::Existing),
            (vec!["-emf", "x"], CanonMode::AllButLast),
            (vec!["-e", "-e", "x"], CanonMode::Existing),
            (vec!["x", "-e"], CanonMode::Existing),
        ] {
            assert_eq!(p(&args).can_mode, Some(want), "{args:?}");
        }
    }

    #[test]
    fn no_newline_and_zero_are_sticky_flags() {
        for f in ["-n", "--no-newline", "--no", "--n"] {
            assert!(p(&[f, "x"]).no_newline, "{f}");
        }
        for f in ["-z", "--zero", "--ze", "--z"] {
            assert!(p(&[f, "x"]).zero, "{f}");
        }
        assert!(p(&["-nn", "x"]).no_newline);
        assert!(p(&["-zz", "x"]).zero);
        assert!(p(&["x", "-z", "-n"]).zero && p(&["x", "-z", "-n"]).no_newline);
        // the two are independent, and neither has an off form
        assert!({
            let a = p(&["-z", "x"]);
            a.zero && !a.no_newline
        });
    }

    /// `-q`/`-s` clear `verbose` and `-v` sets it (readlink.c:125-131): last one wins.
    #[test]
    fn verbose_follows_the_option_order() {
        for f in ["-v", "--verbose", "--verb"] {
            assert!(p(&[f, "x"]).verbose, "{f}");
        }
        for f in ["-q", "--quiet", "--qui", "-s", "--silent", "--si"] {
            assert!(!p(&[f, "x"]).verbose, "{f}");
            assert!(!p(&["-v", f, "x"]).verbose, "[-v {f}]");
        }
        assert!(p(&["-q", "-v", "x"]).verbose);
        assert!(p(&["-s", "-v", "x"]).verbose);
        assert!(!p(&["-v", "-q", "x"]).verbose);
        assert!(p(&["-sv", "x"]).verbose);
        assert!(!p(&["-vs", "x"]).verbose);
        assert!(p(&["-qv", "x"]).verbose, "-qv: v is last");
        assert!(!p(&["-vq", "x"]).verbose, "-vq: q is last");
        assert!(p(&["x", "-v"]).verbose, "an option after an operand counts");
        assert!(!p(&["-v", "-q", "-s", "x"]).verbose);
    }

    #[test]
    fn double_dash_ends_option_processing() {
        assert_eq!(files(&["--", "-z"]), ["-z"]);
        assert!(!p(&["--", "-z", "a"]).zero);
        assert_eq!(files(&["--", "--help"]), ["--help"]);
        assert_eq!(files(&["a", "--", "--", "-q"]), ["a", "--", "-q"]);
        assert!(
            p(&["-z", "--", "-x"]).zero,
            "a flag before `--` still counts"
        );
        assert_eq!(err(&["--"]).message, "missing operand");
    }

    #[test]
    fn help_and_version_flags_are_reported_to_parse() {
        for f in ["--help", "--he", "--h"] {
            assert_eq!(p(&[f]).display, Some(Display::Help), "{f}");
            assert_eq!(p(&[f, "a"]).display, Some(Display::Help), "{f}");
        }
        // `--ver` is not here: glibc finds both `--verbose` and `--version` in it
        for f in ["--version", "--vers"] {
            assert_eq!(p(&[f]).display, Some(Display::Version), "{f}");
        }
        assert_eq!(p(&["--help", "--version"]).display, Some(Display::Help));
        // a name that merely spells one of them is a name
        assert_eq!(p(&["--", "--help"]).display, None);
        assert_eq!(files(&["--", "--version"]), ["--version"]);
        // `-h`/`-V` are not options of GNU readlink 9.4 at all (see
        // `option_errors_are_gnu_words_at_run_level`), so clap's built-ins stay disabled.
        for id in ["help", "version"] {
            let short = command()
                .get_arguments()
                .find(|a| a.get_id() == id)
                .and_then(|a| a.get_short());
            assert_eq!(short, None, "-{id} must not be an option");
        }
    }

    #[test]
    fn missing_operand_is_a_usage_error() {
        for a in [
            &[][..],
            &["-f"][..],
            &["-e", "-m"][..],
            &["-nqz"][..],
            &["--"][..],
            &["--canonicalize"][..],
            &["-vv"][..],
        ] {
            assert_eq!(err(a).message, "missing operand", "{a:?}");
        }
    }

    /// The usage errors the *core* prints, at run level: GNU's words and GNU's exit code
    /// (1: `usage (EXIT_FAILURE)`, readlink.c:138 and 145).
    #[test]
    fn option_errors_are_gnu_words_at_run_level() {
        for (args, want) in [
            (vec!["-x"], "invalid option -- 'x'"),
            // an abbreviation of two long options is ambiguous, with the possibilities in
            // `longopts` order (readlink.c:41-48)
            (
                vec!["--v", "x"],
                "option '--v' is ambiguous; possibilities: '--verbose' '--version'",
            ),
            (
                vec!["--ver", "x"],
                "option '--ver' is ambiguous; possibilities: '--verbose' '--version'",
            ),
            (
                vec!["--canonicalize-", "x"],
                "option '--canonicalize-' is ambiguous; possibilities: '--canonicalize-existing' '--canonicalize-missing'",
            ),
            (
                vec!["--canonicaliz", "x"],
                "option '--canonicaliz' is ambiguous; possibilities: '--canonicalize' '--canonicalize-existing' '--canonicalize-missing'",
            ),
            (vec!["--VERBOSE", "x"], "unrecognized option '--VERBOSE'"),
            (vec!["l", "--bogus"], "unrecognized option '--bogus'"),
            (vec!["-h"], "invalid option -- 'h'"),
            (vec!["-V"], "invalid option -- 'V'"),
            // `--strip` belongs to `realpath`, not to `readlink`
            (vec!["--strip", "x"], "unrecognized option '--strip'"),
            (
                vec!["--definitely-invalid"],
                "unrecognized option '--definitely-invalid'",
            ),
            (
                vec!["--c", "x"],
                "option '--c' is ambiguous; possibilities: '--canonicalize' '--canonicalize-existing' '--canonicalize-missing'",
            ),
            (
                vec!["--canon", "x"],
                "option '--canon' is ambiguous; possibilities: '--canonicalize' '--canonicalize-existing' '--canonicalize-missing'",
            ),
            // no GNU option takes a value, so `=` is a bad option of its own (short) or a
            // rejected argument (long)
            (
                vec!["--quiet=x", "y"],
                "option '--quiet' doesn't allow an argument",
            ),
            (
                vec!["--zero=1", "x"],
                "option '--zero' doesn't allow an argument",
            ),
            (vec!["-z=1", "x"], "invalid option -- '='"),
            (vec!["-e=l", "x"], "invalid option -- '='"),
            // options are read after operands too (optstring "efmnqsvz", no `+`)
            (vec!["x", "-z", "-y"], "invalid option -- 'y'"),
        ] {
            let e = r(&args);
            assert_eq!(e.code, 1, "{args:?}");
            assert!(e.stdout.is_empty(), "{args:?}");
            let want = format!("readlink: {want}\nTry 'readlink --help' for more information.\n");
            assert_eq!(String::from_utf8_lossy(&e.stderr), want, "{args:?}");
        }
    }

    #[test]
    fn help_and_version_beat_the_errors_that_follow_them() {
        for args in [
            vec!["--help", "--definitely-invalid"],
            vec!["--version", "--definitely-invalid"],
            vec!["--he", "-x"],
            vec!["--vers", "--canonicalize-existing"],
        ] {
            let out = r(&args);
            assert_eq!(
                out.code,
                0,
                "{args:?} {:?}",
                String::from_utf8_lossy(&out.stderr)
            );
            assert!(out.stderr.is_empty(), "{args:?}");
            assert!(!out.stdout.is_empty(), "{args:?}");
        }
        // … while an error before one of them is still an error
        let e = r(&["--definitely-invalid", "--help"]);
        assert_eq!(e.code, 1);
        assert!(
            String::from_utf8_lossy(&e.stderr)
                .starts_with("readlink: unrecognized option '--definitely-invalid'")
        );
        assert_eq!(r(&["--help"]).code, 0);
        assert_eq!(r(&[]).code, 1);
    }

    #[test]
    fn help_lists_every_in_scope_option() {
        let text = help_text();
        assert!(
            text.contains("Usage: readlink [OPTION]... FILE..."),
            "{text}"
        );
        for o in [
            "-f, --canonicalize",
            "-e, --canonicalize-existing",
            "-m, --canonicalize-missing",
            "-n, --no-newline",
            "-q, --quiet",
            "-s, --silent",
            "-v, --verbose",
            "-z, --zero",
            "--help",
            "--version",
        ] {
            assert!(text.contains(o), "{o} missing from --help:\n{text}");
        }
        assert!(
            version_text().starts_with("readlink (gvnix, GNU coreutils compatible) 9.4\n"),
            "{}",
            version_text()
        );
    }
}
