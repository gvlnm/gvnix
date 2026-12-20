use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2). Start `command()` from upstream `uu_app()`
// (`src/uu/pathchk/src/pathchk.rs`, 08 §1.1), with the options in GNU 9.4's order so
// the core's ambiguity messages list them as glibc does:
//   -p                     check for most POSIX systems
//   -P                     check for empty names and leading "-"
//       --portability      check for all POSIX systems (equivalent to -p -P)
//       --help             display this help and exit
//       --version          output version information and exit
//   NAME...                the operands to check
// Out of scope: none (spec card §3) — every GNU option for this command is above.
// Upstream's `--posix`/`--posix-special` long forms are NOT declared: GNU does not
// have them (measured: `pathchk --posix x` is `unrecognized option '--posix'`), and
// the card's in-scope list is GNU's.
//
// GNU's optstring is `+pP`: the leading `+` stops option parsing at the first operand,
// so `pathchk --portability x --version` checks `--version` as a name (spec card §7
// pitfall 6). clap has no `+`, but `trailing_var_arg(true)` on the command and on the
// NAME operand gives the same split (that is what upstream does too) — and since
// api-0.4 it is also what the core's option table reads: such a command is checked the
// way `+` does (04 §2, `is_require_order`), options up to the first operand and
// nothing after it. So every glibc option message comes from the core, and `parse()`
// only sees arguments it is left to judge.

/// The arguments of one invocation: the operating mode and the operands.
#[derive(Clone, Debug)]
pub struct PathchkArgs {
    /// The operating mode (upstream's `Mode`, from the three flags).
    pub mode: crate::upstream::pathchk::Mode,
    /// The NAME operands, as typed, in order.
    pub names: Vec<OsString>,
    /// Set instead when `--help` or `--version` was given as an option: GNU prints it
    /// and exits 0 without looking at the operands (glibc handles both while it parses
    /// options, so they win over any operand error).
    pub display: Option<Display>,
}

/// What a `--help`/`--version` option asks for (as in `applets/basename/src/args.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

mod options {
    // upstream: mod options { POSIX, POSIX_SPECIAL, PORTABILITY, PATH }
    pub const POSIX: &str = "posix";
    pub const POSIX_SPECIAL: &str = "posix-special";
    pub const PORTABILITY: &str = "portability";
    pub const PATH: &str = "path";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

// upstream: src/uu/pathchk/src/pathchk.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`uu_app`), adapted: GNU 9.4's options in GNU's order and GNU's usage line, GNU's
// English help rows instead of uucore's localization, no `--posix`/`--posix-special`
// (GNU does not have them; measured), and no `-h`/`-V` — GNU coreutils 9.4 has no
// short form of `--help`/`--version` for `pathchk` (measured: `pathchk -h` and
// `pathchk -V` are `invalid option` errors), which clap's automatic flags would accept.
pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("pathchk")
        .about("Diagnose invalid or non-portable file names.")
        .override_usage("pathchk [OPTION]... NAME...")
        .infer_long_args(true)
        // GNU has no short form of `--help`/`--version`, so no auto `-h`/`-V`: the two
        // long options are declared below as ordinary flags; the text they print is ours
        // (`help_text`, `version_text`), printed by `run.rs` (as in `basename`).
        .disable_help_flag(true)
        .disable_version_flag(true)
        .arg(
            Arg::new(POSIX)
                .short('p')
                .help("check for most POSIX systems")
                .action(ArgAction::SetTrue)
                .overrides_with(POSIX),
        )
        .arg(
            Arg::new(POSIX_SPECIAL)
                .short('P')
                .help("check for empty names and leading \"-\"")
                .action(ArgAction::SetTrue)
                .overrides_with(POSIX_SPECIAL),
        )
        .arg(
            Arg::new(PORTABILITY)
                .long(PORTABILITY)
                .help("check for all POSIX systems (equivalent to -p -P)")
                .action(ArgAction::SetTrue)
                .overrides_with(PORTABILITY),
        )
        .arg(
            Arg::new(HELP)
                .long(HELP)
                .action(ArgAction::SetTrue)
                .overrides_with(HELP)
                .help("display this help and exit"),
        )
        .arg(
            Arg::new(VERSION)
                .long(VERSION)
                .action(ArgAction::SetTrue)
                .overrides_with(VERSION)
                .help("output version information and exit"),
        )
        .arg(
            Arg::new(PATH)
                .action(ArgAction::Append)
                .value_parser(value_parser!(OsString))
                .value_hint(clap::ValueHint::AnyPath)
                .hide(true)
                .trailing_var_arg(true),
        )
        // The same rule, set where the core looks at it: a *command*-level
        // `trailing_var_arg` whose last positional takes no hyphen values is GNU's `+`
        // optstring to the core's option table (`OptTable::is_require_order`,
        // crates/gvnix-applet-api/src/getopt.rs): options are checked up to the first
        // operand, so `pathchk -p` with no name gets glibc's missing-operand shape
        // while `pathchk x --portability` has the operand `--portability` (04 §2,
        // spec card §7 pitfall 6).
        .trailing_var_arg(true)
}

/// The text of `pathchk --help` (stdout, exit 0): GNU 9.4's own, so the two agree byte
/// for byte (spec card §2: "GNU's texts"). Measured with
/// `cargo xtask gnu-run pathchk -- --help`; the golden case `pathchk-help` is recorded
/// from the reference.
pub fn help_text() -> String {
    r#"Usage: pathchk [OPTION]... NAME...
Diagnose invalid or non-portable file names.

  -p                  check for most POSIX systems
  -P                  check for empty names and leading "-"
      --portability   check for all POSIX systems (equivalent to -p -P)
      --help        display this help and exit
      --version     output version information and exit

GNU coreutils online help: <https://www.gnu.org/software/coreutils/>
Report any translation bugs to <https://translationproject.org/team/>
Full documentation <https://www.gnu.org/software/coreutils/pathchk>
or available locally via: info '(coreutils) pathchk invocation'
"#
    .to_string()
}

/// The text of `pathchk --version` (stdout, exit 0). GNU names its package; gvnix names
/// itself, as `b2sum`, `basename`, `date`, `uname` and `sleep` do (NOTES.md,
/// "Deliberate deviations").
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Pathchk as gvnix_applet_api::AppletImpl>::META)
}

// upstream: src/uu/pathchk/src/pathchk.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`uumain`: the flag mapping and the missing-operand error), adapted: the mode comes
// from `crate::upstream::pathchk::Mode::from_flags`, the operands go into
// `PathchkArgs`, and the `UUsageError` becomes a `UsageError` whose text is GNU's
// exactly (spec card §7 pitfall 7: `pathchk: missing operand`).
pub fn parse(m: &ArgMatches, _ctx: &ParseCtx) -> Result<PathchkArgs, UsageError> {
    use options::*;
    // glibc handles `--help`/`--version` while it reads the options, before it looks at
    // the operands: `pathchk --help -q` prints the help and exits 0. Since api-0.4 the
    // core ends option processing there as well, so clap only sees the arguments up to
    // the help option — `pathchk --help --definitely-invalid` prints the help instead of
    // being an error, exactly as GNU does (04 §2). (An operand that merely looks like
    // one of them is not an option — GNU's `+`, which `command()` mirrors — so
    // `pathchk x --help` checks `--help` as a name.)
    let display = if m.get_flag(HELP) {
        Some(Display::Help)
    } else if m.get_flag(VERSION) {
        Some(Display::Version)
    } else {
        None
    };
    if let Some(d) = display {
        return Ok(PathchkArgs {
            mode: crate::upstream::pathchk::Mode::Default,
            names: Vec::new(),
            display: Some(d),
        });
    }
    // Every option error — `invalid option -- 'x'` and `unrecognized option '--posix'`
    // included — has been reported before `parse()` runs: `command()` is a `+`
    // (require-order) command and the core checks it that way (04 §2, api-0.4). What is
    // left here is GNU's operand checking (spec card §7 pitfall 7):
    //   if (argc <= optind)  error (0, 0, "missing operand")
    let names: Vec<OsString> = m
        .get_many::<OsString>(PATH)
        .map(|v| v.cloned().collect())
        .unwrap_or_default();
    if names.is_empty() {
        return Err(UsageError::new("missing operand"));
    }
    // upstream: the `Mode` mapping in `uumain` (kept in `src/upstream/pathchk.rs`).
    let mode = crate::upstream::pathchk::Mode::from_flags(
        m.get_flag(POSIX),
        m.get_flag(POSIX_SPECIAL),
        m.get_flag(PORTABILITY),
    );
    Ok(PathchkArgs {
        mode,
        names,
        display: None,
    })
}

/// What the core hands `parse()`: the arguments of this invocation, up to the last one
/// its check looked at (04 §8; api-0.4 also ends them at a `--help`/`--version`). The
/// tests build a `ParseCtx` the way the core does (as in `applets/basename`).
#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "pathchk".into(),
        args: args.iter().map(OsString::from).collect(),
        ..Default::default()
    }
}

/// The matches the core would hand `parse()` for a vector it accepts — its own check,
/// then clap (04 §2). Vectors the core *rejects* are not reachable this way, so the
/// usage errors they produce are tested through `gvnix_applet_api::testing::run`, which
/// runs the check.
#[cfg(test)]
pub(crate) fn matches_for(args: &[&str]) -> ArgMatches {
    command()
        .try_get_matches_from(std::iter::once("pathchk").chain(args.iter().copied()))
        .unwrap_or_else(|e| panic!("clap must accept {args:?}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> PathchkArgs {
        parse(&matches_for(args), &ctx_for(args)).expect("parse")
    }

    /// What GNU prints for these argument vectors (`cargo xtask gnu-run pathchk -- …`).
    /// The mode mapping is upstream's (`uumain`); the operands are GNU's `+` split.
    #[test]
    fn the_mode_mapping_and_the_operands() {
        use crate::upstream::pathchk::Mode;
        let disc = |m: Mode| std::mem::discriminant(&m);
        let a = p(&["a"]);
        assert_eq!(disc(a.mode), disc(Mode::Default));
        assert_eq!(a.names, vec![os("a")]);
        assert_eq!(disc(p(&["-p", "a"]).mode), disc(Mode::Basic));
        assert_eq!(disc(p(&["-P", "a"]).mode), disc(Mode::Extra));
        assert_eq!(disc(p(&["--portability", "a"]).mode), disc(Mode::Both));
        // `-pP` in one cluster is both (measured: `pathchk -pP x` exits 0)
        assert_eq!(disc(p(&["-pP", "a"]).mode), disc(Mode::Both));
        assert_eq!(disc(p(&["-Pp", "a"]).mode), disc(Mode::Both));
        // repeated flags change nothing
        assert_eq!(disc(p(&["-p", "-p", "a"]).mode), disc(Mode::Basic));
        // several operands, in order, every one kept (spec card §2: all checked even
        // after a bad one)
        assert_eq!(p(&["a", "b", "c"]).names, vec![os("a"), os("b"), os("c")]);
        // an empty operand is an operand like any other (pitfalls 1, 3)
        assert_eq!(p(["-p", ""].as_slice()).names, vec![os("")]);
    }

    /// GNU's `+`: options after the first operand are names, and `--` before any
    /// operand ends option parsing (as in `applets/basename/src/args.rs`; measured:
    /// `pathchk --portability x --version` reports `--version` as a name, pitfall 6).
    #[test]
    fn operands_are_everything_after_the_first_one() {
        let a = p(&["x", "--version"]);
        assert_eq!(a.display, None);
        assert_eq!(a.names, vec![os("x"), os("--version")]);
        let a = p(&["x", "--portability", ""]);
        assert_eq!(a.names, vec![os("x"), os("--portability"), os("")]);
        // before any operand, `--` ends option parsing and is not an operand itself
        // (glibc consumes it; measured: `-p -- aé` reports only `aé`)
        let a = p(&["--", "-p", ""]);
        assert_eq!(a.names, vec![os("-p"), os("")]);
        let a = p(&["-p", "--", "aé"]);
        assert_eq!(a.names, vec![os("aé")]);
        // after an operand, `--` is an operand like any other (measured: `-P x -- -y`
        // reports `--` and `-y` as two names)
        let a = p(&["-P", "x", "--", "-y"]);
        assert_eq!(a.names, vec![os("x"), os("--"), os("-y")]);
        // `-` alone is an operand, not stdin (pitfall 3: it is looked up)
        assert_eq!(p(&["-"]).names, vec![os("-")]);
    }

    /// Spec card §7 pitfall 7: no operand is a usage error, GNU's wording exactly.
    #[test]
    fn missing_operand_is_a_usage_error() {
        for args in [&[][..], &["-p"][..], &["-P"][..], &["--portability"][..]] {
            let e = parse(&matches_for(args), &ctx_for(args)).expect_err("usage error");
            assert_eq!(e.message, "missing operand", "{args:?}");
        }
    }

    /// What a real invocation prints: the core's GNU text, its "Try …" line, exit 1, no
    /// stdout (as in `applets/basename/src/args.rs`).
    fn assert_usage(args: &[&str], message: &str) {
        let out = gvnix_applet_api::testing::run::<crate::Pathchk>(args, b"");
        assert_eq!(out.code, 1, "{args:?} stdout: {:?}", out.stdout);
        assert!(out.stdout.is_empty(), "{args:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            format!("pathchk: {message}\nTry 'pathchk --help' for more information.\n"),
            "{args:?}"
        );
    }

    /// The option errors are the core's (04 §2): glibc's words, exit 1. All were checked
    /// with `cargo xtask gnu-run pathchk -- …`.
    #[test]
    fn option_errors_are_gnus() {
        assert_usage(&["-x"], "invalid option -- 'x'");
        assert_usage(&["-p", "-x"], "invalid option -- 'x'");
        assert_usage(
            &["--definitely-invalid"],
            "unrecognized option '--definitely-invalid'",
        );
        // upstream's `--posix` is not a GNU option (measured)
        assert_usage(&["--posix", "x"], "unrecognized option '--posix'");
        // `-h` and `-V` are NOT options of GNU pathchk (measured): our command declares
        // the long forms only.
        assert_usage(&["-h"], "invalid option -- 'h'");
        assert_usage(&["-V"], "invalid option -- 'V'");
        // and no operand at all (pitfall 7)
        assert_usage(&[], "missing operand");
        assert_usage(&["-p"], "missing operand");
    }

    /// `--help`/`--version` are recognized like glibc's: any unambiguous prefix, and
    /// they win over every operand error and over any option that follows them (the
    /// core ends option processing at them, 04 §2). The *text* they print is GNU's for
    /// `--help` and gvnix's for `--version` (NOTES.md).
    #[test]
    fn help_and_version_are_recognized_like_glibc() {
        for f in ["--help", "--he", "--h", "--version", "--ver", "--v"] {
            let want = if f.starts_with("--h") {
                Display::Help
            } else {
                Display::Version
            };
            assert_eq!(p(&[f]).display, Some(want), "{f}");
        }
        for args in [
            &["--help"][..],
            &["--help", "-x"][..], // `-x` is never reached
            &["--help", "x"][..],  // … nor is any operand
            &["--help", "--definitely-invalid"][..],
            &["--version", "-x"][..],
            &["-p", "--version"][..],
        ] {
            let out = gvnix_applet_api::testing::run::<crate::Pathchk>(args, b"");
            assert_eq!(
                out.code,
                0,
                "{args:?} stderr: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            assert!(out.stderr.is_empty(), "{args:?}");
            assert!(!out.stdout.is_empty(), "{args:?} printed nothing");
        }
        // … but after the first operand they are names, not options (GNU's `+`,
        // pitfall 6)
        assert_eq!(p(&["x", "--help"]).display, None);
        assert_eq!(p(&["x", "--version"]).display, None);
        // a lone `--` ends option parsing
        let a = p(&["--", "x"]);
        assert_eq!(a.display, None);
        assert_eq!(a.names, vec![os("x")]);
    }

    /// G11: `--help` lists every in-scope option (spec card §2), and the help text is
    /// GNU 9.4's own.
    #[test]
    fn help_lists_every_in_scope_option() {
        let h = help_text();
        for o in ["-p", "-P", "--portability", "--help", "--version"] {
            assert!(h.contains(o), "{o} missing from --help:\n{h}");
        }
        assert!(h.starts_with("Usage: pathchk [OPTION]... NAME...\n"), "{h}");
        assert!(h.ends_with("pathchk invocation'\n"), "{h}");
        assert!(version_text().starts_with("pathchk (gvnix, GNU coreutils compatible) 9.4\n"));
    }

    fn os(s: &str) -> OsString {
        OsString::from(s)
    }
}
