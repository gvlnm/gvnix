use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2). `command()` starts from upstream `uu_app()`
// (`src/uu/realpath/src/realpath.rs:131-220`) with the long options in GNU's
// `longopts` order instead (realpath.c:45-60), because the core's usage check lists
// ambiguous possibilities in the order they are defined (04 §2):
//
//   canonicalize-existing (-e), canonicalize-missing (-m), relative-to=DIR,
//   relative-base=DIR, quiet (-q), strip (-s) / no-symlinks (-s), zero (-z),
//   logical (-L), physical (-P), --help, --version
//
// Out of scope: none (spec card §3). `-E`/`--canonicalize`, which upstream defines
// (`realpath.rs:176-182`), is **not** a GNU 9.4 option —
// `cargo xtask gnu-run realpath -- -E x` is `invalid option -- 'E'` — so it is not
// declared at all and the core reports it as GNU does.
//
// GNU's optstring is `"eLmPqsz"` (realpath.c:189): no `+`, so options are recognised
// anywhere, including after an operand (`realpath a -z` sets `-z`), and an option-looking
// operand is an option (`realpath x -q` is `invalid option -- 'q'`). So no
// `trailing_var_arg`, like `dirname` and unlike `basename`.
//
// GNU has no short `-h`/`-V` for realpath (both are `invalid option`), so clap's automatic
// help/version flags are disabled and `--help`/`--version` are ordinary `SetTrue` flags
// with the ids `help`/`version`; 04 §2: the core ends option processing at the first of
// those, as glibc's option loop does.

/// The option ids, taken from upstream (`realpath.rs:27-38`) so `command()` and `parse()`
/// read as upstream's. `HELP`/`VERSION` are ours: upstream gets those from clap.
mod options {
    pub const CANONICALIZE_EXISTING: &str = "canonicalize-existing";
    pub const CANONICALIZE_MISSING: &str = "canonicalize-missing";
    pub const RELATIVE_TO: &str = "relative-to";
    pub const RELATIVE_BASE: &str = "relative-base";
    pub const QUIET: &str = "quiet";
    pub const STRIP: &str = "strip";
    pub const ZERO: &str = "zero";
    pub const LOGICAL: &str = "logical";
    pub const PHYSICAL: &str = "physical";
    pub const FILES: &str = "files";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

/// What a `--help`/`--version` option asks for: glibc prints it inside the option loop and
/// exits, before looking at the operands (realpath.c:226-227).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// The validated arguments. `can_mode` is exactly GNU's `can_mode` word
/// (`canonicalize_mode_t`, canonicalize.h:33-46): the chosen existence mode, and whether
/// links are expanded. `logical` is GNU's `logical` flag (realpath.c:40), which makes
/// `realpath_canon` canonicalize twice (realpath.c:96-108).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RealpathArgs {
    /// The FILE operands, in order (realpath.c:272 iterates `argv[optind..]`).
    pub files: Vec<OsString>,
    /// `CAN_EXISTING` | `CAN_ALL_BUT_LAST` | `CAN_MISSING`, plus `CAN_NOLINKS`.
    pub can_mode: u32,
    /// `-L`: resolve `..` before symlinks (realpath.c:202-205).
    pub logical: bool,
    /// `-q`: suppress the per-operand errors (realpath.c:214-215, `verbose = false`).
    pub quiet: bool,
    /// `-z`: NUL-terminated output (realpath.c:217-219).
    pub zero: bool,
    /// `--relative-to=DIR`, as given (it is canonicalized in `run`, not here: 04 §2 says
    /// validation belongs in `parse`, but this one needs the file system).
    pub relative_to: Option<OsString>,
    /// `--relative-base=DIR`, as given.
    pub relative_base: Option<OsString>,
    /// Set instead when `--help`/`--version` was the option acted on.
    pub display: Option<Display>,
}

// upstream: src/uu/realpath/src/realpath.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`uu_app`), adapted: GNU's `longopts` order and help wording, no `-E`/`--canonicalize`
// (not in GNU 9.4), no `NonEmptyOsStringParser` (an empty operand is GNU's *runtime*
// `ENOENT`, not a parse error — see `tests/golden/text.yaml:realpath-empty-operand`), no
// clap `overrides_with_all` (the flags are applied in command-line order in `parse()`, as
// glibc's option loop does), and `--help`/`--version` as flags rather than clap's built-ins.
// Kept from upstream: `infer_long_args(true)`, the option ids and value names,
// `--strip`'s visible alias `--no-symlinks`, and `ValueHint::AnyPath` on the operands.
pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("realpath")
        .about("Print the resolved absolute file name;\nall but the last component must exist")
        .override_usage("realpath [OPTION]... FILE...")
        // as `head` does: the usage line first, then the description, as GNU prints them
        .help_template("{usage-heading} {usage}\n\n{about-with-newline}\n{options}\n{after-help}")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .args_override_self(true)
        .infer_long_args(true)
        .arg(
            Arg::new(CANONICALIZE_EXISTING)
                .short('e')
                .long(CANONICALIZE_EXISTING)
                .display_order(1)
                .help("all components of the path must exist")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(CANONICALIZE_MISSING)
                .short('m')
                .long(CANONICALIZE_MISSING)
                .display_order(2)
                .help("no path components need exist or be a directory")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(RELATIVE_TO)
                .long(RELATIVE_TO)
                .display_order(6)
                .value_name("DIR")
                .value_parser(value_parser!(OsString))
                // glibc takes a hyphen value for a required argument
                .allow_hyphen_values(true)
                .help("print the resolved path relative to DIR"),
        )
        .arg(
            Arg::new(RELATIVE_BASE)
                .long(RELATIVE_BASE)
                .display_order(7)
                .value_name("DIR")
                .value_parser(value_parser!(OsString))
                .allow_hyphen_values(true)
                .help("print absolute paths unless paths below DIR"),
        )
        .arg(
            Arg::new(QUIET)
                .short('q')
                .long(QUIET)
                .display_order(5)
                .help("suppress most error messages")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(STRIP)
                .short('s')
                .long(STRIP)
                .display_order(8)
                .visible_alias("no-symlinks")
                .help("don't expand symlinks")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(ZERO)
                .short('z')
                .long(ZERO)
                .display_order(9)
                .help("end each output line with NUL, not newline")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(LOGICAL)
                .short('L')
                .long(LOGICAL)
                .display_order(3)
                .help("resolve '..' components before symlinks")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(PHYSICAL)
                .short('P')
                .long(PHYSICAL)
                .display_order(4)
                .help("resolve symlinks as encountered (default)")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(HELP)
                .long(HELP)
                .display_order(10)
                .action(ArgAction::SetTrue)
                .help("display this help and exit"),
        )
        .arg(
            Arg::new(VERSION)
                .long(VERSION)
                .display_order(11)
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
             realpath ./f              -> the absolute path of ./f, following symlinks\n  \
             realpath -m a/../b/./c    -> a path that need not exist\n  \
             realpath --relative-to=/usr/bin /usr/share/doc -> ../share/doc",
        )
}

/// The text of `realpath --help` (stdout, exit 0). G11 asks for every in-scope option to
/// be listed, not for GNU's bytes; the wording follows GNU's option rows (realpath.c:76-86).
pub fn help_text() -> String {
    command().render_help().to_string()
}

/// The text of `realpath --version` (stdout, exit 0). GNU prints its package and copyright;
/// gvnix names itself, as the other applets do.
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Realpath as gvnix_applet_api::AppletImpl>::META)
}

// upstream: src/uu/realpath/src/realpath.rs@… (`uumain`, lines 74-129), adapted: the
// option reading is glibc's option loop in argv order (`uumain` asks clap for each flag
// and picks by hand), the result goes into `RealpathArgs` instead of locals, the
// canonicalization and output happen in `run.rs`, and upstream's `quiet` handling
// (`set_exit_code` without printing) is the core's `io.soft_error` + `--quiet` check.
pub fn parse(m: &ArgMatches, _: &ParseCtx) -> Result<RealpathArgs, UsageError> {
    use options::*;
    // glibc prints `--help`/`--version` from inside the option loop and exits
    // (realpath.c:226-227), so they win over the missing-operand error and over anything
    // that follows them; since api-0.4 the core ends option processing there too.
    let display = if m.get_flag(HELP) {
        Some(Display::Help)
    } else if m.get_flag(VERSION) {
        Some(Display::Version)
    } else {
        None
    };
    if let Some(d) = display {
        return Ok(RealpathArgs {
            files: Vec::new(),
            can_mode: crate::canonicalize::CAN_ALL_BUT_LAST,
            logical: false,
            quiet: false,
            zero: false,
            relative_to: None,
            relative_base: None,
            display: Some(d),
        });
    }
    // Every option error (`invalid option -- 'x'`, `unrecognized option '--foo'`,
    // `option '--relative-to' requires an argument`, `option '--c' is ambiguous; …`) was
    // reported by the core before clap ran (04 §2). What is left here is GNU's own
    // operand check (realpath.c:233-237):
    //   if (optind >= argc) { error (0, 0, "missing operand"); usage (EXIT_FAILURE); }
    let files: Vec<OsString> = m
        .get_many::<OsString>(FILES)
        .map(|v| v.cloned().collect())
        .unwrap_or_default();
    if files.is_empty() {
        return Err(UsageError::new("missing operand"));
    }

    // `can_mode` starts as CAN_ALL_BUT_LAST (realpath.c:175) and the options are applied
    // in the order they appear, each one doing exactly what its `case` does
    // (realpath.c:192-219). `m.ids()`/`indices_of` give the occurrences with their
    // positions in the argument vector, the same way `ls` reads its flag conflicts.
    let mut events: Vec<(usize, char)> = Vec::new();
    for (id, flag) in [
        (CANONICALIZE_EXISTING, 'e'),
        (CANONICALIZE_MISSING, 'm'),
        (LOGICAL, 'L'),
        (STRIP, 's'),
        (PHYSICAL, 'P'),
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
    let mut can_mode = crate::canonicalize::CAN_ALL_BUT_LAST;
    let mut logical = false;
    for (_, c) in events {
        match c {
            // can_mode &= ~CAN_MODE_MASK; can_mode |= CAN_EXISTING (realpath.c:194-197)
            'e' => {
                can_mode &= !MODE_MASK;
                can_mode |= crate::canonicalize::CAN_EXISTING;
            }
            // can_mode |= CAN_NOLINKS; logical = true (realpath.c:202-205)
            'L' => {
                can_mode |= crate::canonicalize::CAN_NOLINKS;
                logical = true;
            }
            'm' => {
                can_mode &= !MODE_MASK;
                can_mode |= crate::canonicalize::CAN_MISSING;
            }
            // can_mode |= CAN_NOLINKS; logical = false (realpath.c:206-209)
            's' => {
                can_mode |= crate::canonicalize::CAN_NOLINKS;
                logical = false;
            }
            // can_mode &= ~CAN_NOLINKS; logical = false (realpath.c:210-213)
            _ => {
                can_mode &= !crate::canonicalize::CAN_NOLINKS;
                logical = false;
            }
        }
    }
    Ok(RealpathArgs {
        files,
        can_mode,
        logical,
        quiet: m.get_flag(QUIET),
        zero: m.get_flag(ZERO),
        // `relative_to = optarg` / `relative_base = optarg`: a later occurrence replaces an
        // earlier one (realpath.c:220-225); clap's `args_override_self(true)` does that.
        relative_to: m.get_one::<OsString>(RELATIVE_TO).cloned(),
        relative_base: m.get_one::<OsString>(RELATIVE_BASE).cloned(),
        display: None,
    })
}

/// `CAN_MODE_MASK` (lib/canonicalize.c:183): the two bits the three existence modes share.
const MODE_MASK: u32 = 3;

/// What the core hands `parse()`: the arguments of this invocation (04 §8). `parse()` does
/// not read them; every option in what it is given is already validated. The tests build a
/// `ParseCtx` the way the core does.
#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "realpath".into(),
        args: args.iter().map(OsString::from).collect(),
        ..Default::default()
    }
}

/// The matches the core would hand `parse()` for a vector it accepts — its own check, then
/// clap (04 §2). Vectors the core *rejects* are not reachable this way, so the usage
/// errors they produce are tested through `gvnix_applet_api::testing::run`, which runs the
/// check.
#[cfg(test)]
pub(crate) fn matches_for(args: &[&str]) -> ArgMatches {
    command()
        .try_get_matches_from(std::iter::once("realpath").chain(args.iter().copied()))
        .unwrap_or_else(|e| panic!("clap must accept {args:?}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canonicalize::{CAN_ALL_BUT_LAST, CAN_EXISTING, CAN_MISSING, CAN_NOLINKS};

    fn p(args: &[&str]) -> RealpathArgs {
        parse(&matches_for(args), &ctx_for(args)).expect("parse")
    }

    fn err(args: &[&str]) -> UsageError {
        parse(&matches_for(args), &ctx_for(args)).expect_err("usage error")
    }

    /// A whole in-process invocation: the core's option check, then clap, then `parse()`
    /// and `run()` (04 §2).
    fn r(args: &[&str]) -> gvnix_applet_api::testing::RunOutput {
        gvnix_applet_api::testing::run::<crate::Realpath>(args, b"")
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
        // first, a file named `-` for the second); the first `--` ends options
        assert_eq!(files(&["", "-", "--", "--"]), ["", "-", "--"]);
        assert_eq!(p(&["x"]).can_mode, CAN_ALL_BUT_LAST);
        assert!(!p(&["x"]).logical);
        assert!(!p(&["x"]).quiet);
        assert!(!p(&["x"]).zero);
        assert_eq!(p(&["x"]).relative_to, None);
        assert_eq!(p(&["x"]).relative_base, None);
    }

    /// G3 item 1: `-e`/`--canonicalize-existing` and `-m`, alone, abbreviated, repeated.
    #[test]
    fn existence_modes_in_every_form_gnu_allows() {
        for f in [
            "-e",
            "--canonicalize-existing",
            "--canonicalize-e",
            "--canonicalize-ex",
        ] {
            // a unique long prefix, as glibc allows
            assert_eq!(p(&[f, "x"]).can_mode, CAN_EXISTING, "{f}");
        }
        for f in [
            "-m",
            "--canonicalize-missing",
            "--canonicalize-miss",
            "--canonicalize-m",
        ] {
            assert_eq!(p(&[f, "x"]).can_mode, CAN_MISSING, "{f}");
        }
        // the last of `-e`/`-m` wins, as in glibc's option loop; a cluster counts as its
        // own order
        assert_eq!(p(&["-e", "-m", "x"]).can_mode, CAN_MISSING);
        assert_eq!(p(&["-m", "-e", "x"]).can_mode, CAN_EXISTING);
        assert_eq!(p(&["-em", "x"]).can_mode, CAN_MISSING);
        assert_eq!(p(&["-me", "x"]).can_mode, CAN_EXISTING);
        assert_eq!(p(&["-e", "-e", "x"]).can_mode, CAN_EXISTING);
        // an option after an operand still counts: no `+` in the optstring
        assert_eq!(p(&["x", "-e"]).can_mode, CAN_EXISTING);
    }

    /// `-s`/`--strip`/`--no-symlinks`, `-L`, `-P`: `CAN_NOLINKS` and `logical`, in the
    /// order the options appear (realpath.c:202-213).
    #[test]
    fn link_modes_follow_glibc_option_order() {
        for f in ["-s", "--strip", "--no-symlinks", "--no", "--st"] {
            let a = p(&[f, "x"]);
            assert_eq!(a.can_mode & CAN_NOLINKS, CAN_NOLINKS, "{f}");
            assert!(!a.logical, "{f}");
        }
        let a = p(&["-L", "x"]);
        assert_eq!(a.can_mode & CAN_NOLINKS, CAN_NOLINKS);
        assert!(a.logical);
        let a = p(&["-P", "x"]);
        assert_eq!(a.can_mode & CAN_NOLINKS, 0);
        assert!(!a.logical);
        // last wins, and both halves change together
        for (args, nolinks, logical) in [
            (vec!["-s", "-L", "x"], true, true),
            (vec!["-L", "-s", "x"], true, false),
            (vec!["-L", "-P", "x"], false, false),
            (vec!["-P", "-L", "x"], true, true),
            (vec!["-s", "-P", "x"], false, false),
            (vec!["-P", "-s", "x"], true, false),
            (vec!["-sL", "x"], true, true),
            (vec!["-Ls", "x"], true, false),
            (vec!["x", "-P", "-s"], true, false),
        ] {
            let a = p(&args);
            assert_eq!(a.can_mode & CAN_NOLINKS != 0, nolinks, "{args:?}");
            assert_eq!(a.logical, logical, "{args:?}");
        }
        // the existence mode is untouched by the link mode, and the other way round
        assert_eq!(p(&["-e", "-s", "x"]).can_mode & MODE_MASK, CAN_EXISTING);
        assert_eq!(p(&["-m", "-L", "x"]).can_mode & MODE_MASK, CAN_MISSING);
        assert_eq!(p(&["-s", "x"]).can_mode & MODE_MASK, CAN_ALL_BUT_LAST);
    }

    #[test]
    fn quiet_and_zero_are_flags() {
        for f in ["-q", "--quiet", "--qui", "--q"] {
            assert!(p(&[f, "x"]).quiet, "{f}");
        }
        for f in ["-z", "--zero", "--ze", "--z"] {
            assert!(p(&[f, "x"]).zero, "{f}");
        }
        assert!(p(&["-qq", "x"]).quiet);
        assert!(p(&["-zz", "x"]).zero);
        assert!(p(&["x", "-z", "-q", "y"]).zero);
        assert!(p(&["-zq", "x"]).zero && p(&["-zq", "x"]).quiet);
    }

    #[test]
    fn relative_options_take_any_value_last_wins() {
        let a = p(&["--relative-to=d", "x"]);
        assert_eq!(a.relative_to.as_deref(), Some(OsStr::new("d")));
        assert_eq!(
            p(&["--relative-to=d", "--relative-to=e", "x"])
                .relative_to
                .as_deref(),
            Some(OsStr::new("e"))
        );
        assert_eq!(
            p(&["--relative-base=b", "x"]).relative_base.as_deref(),
            Some(OsStr::new("b"))
        );
        // an abbreviation, and `=` with an empty value (GNU rejects it only at runtime)
        assert_eq!(
            p(&["--relative-t", "d", "x"]).relative_to.as_deref(),
            Some(OsStr::new("d"))
        );
        assert_eq!(
            p(&["--relative-b", "b", "x"]).relative_base.as_deref(),
            Some(OsStr::new("b"))
        );
        assert_eq!(
            p(&["--relative-to=", "x"]).relative_to.as_deref(),
            Some(OsStr::new(""))
        );
        // glibc takes a hyphen value for a required argument
        assert_eq!(
            p(&["--relative-to=-x", "f"]).relative_to.as_deref(),
            Some(OsStr::new("-x"))
        );
        assert_eq!(
            p(&["--relative-to", "-x", "f"]).relative_to.as_deref(),
            Some(OsStr::new("-x"))
        );
        // the operands are unaffected by the values
        assert_eq!(files(&["--relative-to", "d", "a", "b"]), ["a", "b"]);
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
        for f in ["--version", "--ver", "--v"] {
            assert_eq!(p(&[f]).display, Some(Display::Version), "{f}");
        }
        assert_eq!(p(&["--help", "--version"]).display, Some(Display::Help));
        // a name that merely spells one of them is a name
        assert_eq!(p(&["--", "--help"]).display, None);
        assert_eq!(files(&["--", "--version"]), ["--version"]);
        // `-h`/`-V` are not options of GNU realpath 9.4 at all (`option_errors_are_gnu_words_at_run_level`
        // pins what they print), and `--help`/`--version` have no short form here either.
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
            &["-e"][..],
            &["-zq"][..],
            &["--"][..],
            &["--relative-to=d"][..],
            &["--relative-base=d"][..],
            &["-emP"][..],
        ] {
            assert_eq!(err(a).message, "missing operand", "{a:?}");
        }
    }

    /// The usage errors the *core* prints, at run level: GNU's words and GNU's exit code
    /// (1: `usage (EXIT_FAILURE)`, realpath.c:229 and 236).
    #[test]
    fn option_errors_are_gnu_words_at_run_level() {
        for (args, want) in [
            (vec!["-x"], "invalid option -- 'x'"),
            // a long name has no single-letter form unless a long option starts with it:
            // `--m`/`--e` are not prefixes of any of GNU's (realpath.c:47-56)
            (vec!["--m", "x"], "unrecognized option '--m'"),
            (vec!["--e", "x"], "unrecognized option '--e'"),
            (vec!["x", "-q", "-x"], "invalid option -- 'x'"),
            (vec!["-h"], "invalid option -- 'h'"),
            (vec!["-V"], "invalid option -- 'V'"),
            // `-E` is upstream's, not GNU 9.4's
            (vec!["-E", "x"], "invalid option -- 'E'"),
            (
                vec!["--definitely-invalid"],
                "unrecognized option '--definitely-invalid'",
            ),
            (
                vec!["--c", "x"],
                "option '--c' is ambiguous; possibilities: '--canonicalize-existing' '--canonicalize-missing'",
            ),
            (
                vec!["--relative", "x"],
                "option '--relative' is ambiguous; possibilities: '--relative-to' '--relative-base'",
            ),
            (
                vec!["--relative-to"],
                "option '--relative-to' requires an argument",
            ),
            (
                vec!["--relative-ba"],
                "option '--relative-base' requires an argument",
            ),
            (
                vec!["--quiet=x", "y"],
                "option '--quiet' doesn't allow an argument",
            ),
            (vec!["-z=1", "x"], "invalid option -- '='"),
        ] {
            let e = r(&args);
            assert_eq!(e.code, 1, "{args:?}");
            assert!(e.stdout.is_empty(), "{args:?}");
            let want = format!("realpath: {want}\nTry 'realpath --help' for more information.\n");
            assert_eq!(String::from_utf8_lossy(&e.stderr), want, "{args:?}");
        }
    }

    #[test]
    fn help_and_version_beat_the_errors_that_follow_them() {
        for args in [
            vec!["--help", "--definitely-invalid"],
            vec!["--version", "--definitely-invalid"],
            vec!["--he", "-x"],
            vec!["--ver", "--relative-to"],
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
                .starts_with("realpath: unrecognized option '--definitely-invalid'")
        );
        assert_eq!(r(&["--help"]).code, 0);
        assert_eq!(r(&[]).code, 1);
    }

    #[test]
    fn help_lists_every_in_scope_option() {
        let text = help_text();
        assert!(
            text.contains("Usage: realpath [OPTION]... FILE..."),
            "{text}"
        );
        for o in [
            "-e, --canonicalize-existing",
            "-m, --canonicalize-missing",
            "--relative-to",
            "--relative-base",
            "-q, --quiet",
            "-s, --strip",
            "--no-symlinks",
            "-z, --zero",
            "-L, --logical",
            "-P, --physical",
            "--help",
            "--version",
        ] {
            assert!(text.contains(o), "{o} missing from --help:\n{text}");
        }
        assert!(
            version_text().starts_with("realpath (gvnix, GNU coreutils compatible) 9.4\n"),
            "{}",
            version_text()
        );
    }
}
