use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2): `-p, --parents`, `-m, --mode=MODE` (symbolic or octal),
// `-v, --verbose`. Out of scope (spec card §3): `-Z` and `--context`, kept in `command()`
// so `--help` lists them and refused by `parse()` with `UsageError::unsupported`.
//
// The option table below is upstream's `uu_app()` (08 §1.1 approach 3) with three changes,
// each marked where it is used:
//   * GNU's option order and wording instead of `uucore::translate!`. GNU's `long_options`
//     (src/mkdir.c:39-48 of coreutils 9.4) is `context, mode, parents, verbose, help,
//     version`, and the core prints glibc's ambiguity list in declaration order (04 §2).
//   * clap's automatic `-h`/`-V` are off: GNU's optstring is `"pm:vZ"` (mkdir.c:212), so
//     `mkdir -h` is `invalid option -- 'h'` (`measured: cargo xtask gnu-run mkdir -- -h`).
//   * the operands are not `.required(true)`: GNU's own message is `mkdir: missing
//     operand` (mkdir.c:257-261), which `parse()` produces. Upstream's requirement is
//     listed in UPSTREAM.md.
//
// GNU's optstring has no leading `+`, so options are recognised after operands
// (`mkdir a -v` is verbose) — no `trailing_var_arg`, and the positional is a plain value.

/// The option ids, as in upstream `src/uu/mkdir/src/mkdir.rs` (`mod options`); `HELP` and
/// `VERSION` are ours (upstream takes them from clap).
mod options {
    pub const MODE: &str = "mode";
    pub const PARENTS: &str = "parents";
    pub const VERBOSE: &str = "verbose";
    pub const SECURITY_CONTEXT: &str = "z";
    pub const CONTEXT: &str = "context";
    pub const DIRS: &str = "dirs";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

#[derive(Clone, Debug)]
pub struct MkdirArgs {
    /// `-p`: make and do not complain about ancestor directories.
    pub parents: bool,
    /// `-v`: report every directory made (the only thing that makes a field present).
    pub verbose: bool,
    /// `-m MODE` as typed, syntax-checked. `None` means the default `a=rwx - umask`.
    /// The value of the mode is computed in `run()`: it needs the run's umask, which
    /// `parse()` is not given.
    pub mode: Option<String>,
    /// The DIRECTORY operands, in order.
    pub operands: Vec<OsString>,
}

pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("mkdir")
        // the version clap prints for `--version`; the core sets the same on its copy of
        // the command (crates/gvnix-applet-api/src/registry.rs:157), and clap's
        // `ArgAction::Version` debug-asserts that it is present.
        .version(<crate::Mkdir as AppletImpl>::META.version)
        .about("Create the DIRECTORY(ies), if they do not already exist.")
        .override_usage("mkdir [OPTION]... DIRECTORY...")
        .disable_help_flag(true)
        .disable_version_flag(true)
        // GNU accepts a repeated option (`mkdir -p -p d` is `-p`), as upstream's
        // `overrides_with(PARENTS)` does; `args_override_self` does it for all of them.
        .args_override_self(true)
        .infer_long_args(true)
        // GNU's `--context[=CTX]` (longopts[0], mkdir.c:41): the value is optional.
        .arg(
            Arg::new(CONTEXT)
                .long(CONTEXT)
                .value_name("CTX")
                .num_args(0..=1)
                .help(
                    "like -Z, or if CTX is specified then set the SELinux or SMACK \
                       security context to CTX",
                ),
        )
        .arg(
            Arg::new(MODE)
                .short('m')
                .long(MODE)
                .value_name("MODE")
                .allow_hyphen_values(true)
                .num_args(1)
                .value_parser(value_parser!(OsString))
                .help("set file mode (as in chmod), not a=rwx - umask"),
        )
        .arg(
            Arg::new(PARENTS)
                .short('p')
                .long(PARENTS)
                .action(ArgAction::SetTrue)
                .help(
                    "no error if existing, make parent directories as needed, \
                       with their file modes unaffected by any -m option",
                ),
        )
        .arg(
            Arg::new(VERBOSE)
                .short('v')
                .long(VERBOSE)
                .action(ArgAction::SetTrue)
                .help("print a message for each created directory"),
        )
        .arg(
            Arg::new(SECURITY_CONTEXT)
                .short('Z')
                .action(ArgAction::SetTrue)
                .help(
                    "set SELinux security context of each created directory \
                       to the default type",
                ),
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
        .arg(
            Arg::new(DIRS)
                .action(ArgAction::Append)
                .num_args(1..)
                .value_parser(value_parser!(OsString))
                .value_hint(clap::ValueHint::DirPath),
        )
}

/// The mode `parse_gnu_mode` is called with: the bits GNU's `mode_adjust` starts from,
/// `S_IRWXUGO` on a directory (`a=rwx`, plus `S_IFDIR` so that `X` means `x`; measured:
/// `gvnix mkdir -m 'a+x' d` gives 777, not 700 — the base is `a=rwx`, not 0).
pub const DIR_BASE: u32 = 0o40_777;

/// `-m MODE` is validated here so that a bad mode is reported before any directory is
/// made, as GNU does (`mode_compile` fails in `main`, mkdir.c:288-291, and `error` exits
/// with `EXIT_FAILURE`). Only the syntax is checked: the value depends on the umask.
fn mode_spec(m: &ArgMatches) -> Result<Option<String>, UsageError> {
    let Some(os) = m.get_one::<OsString>(options::MODE) else {
        return Ok(None);
    };
    // GNU: `error (EXIT_FAILURE, 0, "invalid mode %s", quote (specified_mode))` — a
    // `die()`, not `usage()`, so **no** "Try 'mkdir --help'" line follows it (measured:
    // `mkdir -m bogus d` prints one line and exits 1). `UsageError::fatal` is that form.
    let bad = || {
        UsageError::fatal(
            format!(
                "invalid mode {}",
                quote_name(os.as_os_str(), QuoteStyle::Locale)
            ),
            1,
        )
    };
    // A mode specification is ASCII, so bytes that are not valid UTF-8 are not a mode;
    // the message still carries them (quoting works on bytes).
    let Some(spec) = os.to_str() else {
        return Err(bad());
    };
    if parse_gnu_mode(spec, DIR_BASE, 0).is_err() {
        return Err(bad());
    }
    Ok(Some(spec.to_owned()))
}

pub fn parse(m: &ArgMatches, _: &ParseCtx) -> Result<MkdirArgs, UsageError> {
    use options::*;
    // Spec card §3: out of scope, refused rather than half-implemented.
    if m.get_flag(SECURITY_CONTEXT) {
        return Err(UsageError::unsupported("-Z"));
    }
    if m.contains_id(CONTEXT) {
        return Err(UsageError::unsupported("--context"));
    }
    let operands: Vec<OsString> = m
        .get_many::<OsString>(DIRS)
        .map(|v| v.cloned().collect())
        .unwrap_or_default();
    if operands.is_empty() {
        // mkdir.c:257-261: `error (0, 0, "missing operand")` then `usage (EXIT_FAILURE)`;
        // the core adds the "Try 'mkdir --help'…" line (04 §2).
        return Err(UsageError::new("missing operand"));
    }
    Ok(MkdirArgs {
        parents: m.get_flag(PARENTS),
        verbose: m.get_flag(VERBOSE),
        mode: mode_spec(m)?,
        operands,
    })
}

#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "mkdir".into(),
        args: args.iter().map(OsString::from).collect(),
        ..Default::default()
    }
}

#[cfg(test)]
pub(crate) fn matches_for(args: &[&str]) -> ArgMatches {
    command()
        .try_get_matches_from(std::iter::once("mkdir").chain(args.iter().copied()))
        .unwrap_or_else(|e| panic!("clap must accept {args:?}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> MkdirArgs {
        parse(&matches_for(args), &ctx_for(args)).expect("parse")
    }

    fn err(args: &[&str]) -> UsageError {
        parse(&matches_for(args), &ctx_for(args)).expect_err("usage error")
    }

    /// G3 item 1: every in-scope flag, alone, in a cluster, long, with `=`, abbreviated.
    #[test]
    fn the_in_scope_flags() {
        let a = p(&["d"]);
        assert!(!a.parents && !a.verbose);
        assert_eq!(a.mode, None);
        assert_eq!(a.operands, [OsString::from("d")]);
        assert!(p(&["-p", "d"]).parents);
        assert!(p(&["--parents", "d"]).parents);
        assert!(p(&["--parent", "d"]).parents, "long option abbreviation");
        assert!(p(&["-v", "d"]).verbose);
        assert!(p(&["--verbose", "d"]).verbose);
        assert_eq!(p(&["-m", "700", "d"]).mode.as_deref(), Some("700"));
        assert_eq!(p(&["-m700", "d"]).mode.as_deref(), Some("700"));
        assert_eq!(
            p(&["--mode=700", "d"]).mode.as_deref(),
            Some("700"),
            "long option with `=`"
        );
        assert_eq!(
            p(&["--mode", "u=rwx,go=", "d"]).mode.as_deref(),
            Some("u=rwx,go="),
            "long option with a separate value"
        );
        assert_eq!(p(&["--mo", "700", "d"]).mode.as_deref(), Some("700"));
    }

    #[test]
    fn combined_short_flags_and_repetition() {
        let a = p(&["-pv", "a/b"]);
        assert!(a.parents && a.verbose);
        let a = p(&["-vp", "a/b"]);
        assert!(a.parents && a.verbose);
        let a = p(&["-pm", "700", "d"]);
        assert!(a.parents);
        assert_eq!(a.mode.as_deref(), Some("700"));
        let a = p(&["-p", "-p", "d"]);
        assert!(
            a.parents,
            "repeated -p is one flag (upstream's test_mkdir_parent)"
        );
        // `-m` takes a value that starts with a dash, as glibc does for `m:`
        assert_eq!(p(&["-m", "-w", "d"]).mode.as_deref(), Some("-w"));
    }

    #[test]
    fn options_after_operands_are_still_options() {
        // GNU's optstring has no `+`, so `mkdir a -v` is verbose.
        let a = p(&["a", "-v"]);
        assert!(a.verbose);
        assert_eq!(a.operands, [OsString::from("a")]);
        // `--` ends the options; what follows is an operand
        let a = p(&["--", "-p"]);
        assert!(!a.parents);
        assert_eq!(a.operands, [OsString::from("-p")]);
    }

    #[test]
    fn several_operands_in_order() {
        let a = p(&["one", "two three", "./-x", "f/g"]);
        assert_eq!(
            a.operands,
            [
                OsString::from("one"),
                OsString::from("two three"),
                OsString::from("./-x"),
                OsString::from("f/g"),
            ]
        );
        // an operand that looks like an option is an option for GNU too (`mkdir -x` is
        // `invalid option -- 'x'`), and an operand after `--` is an operand
        let a = p(&["a", "--", "-x"]);
        assert_eq!(a.operands, [OsString::from("a"), OsString::from("-x")]);
    }

    #[test]
    fn no_operand_is_gnus_missing_operand() {
        for args in [&[][..], &["-p"][..], &["-m", "700"][..], &["--"][..]] {
            assert_eq!(err(args).message, "missing operand", "{args:?}");
            assert!(err(args).hint, "GNU adds the Try line");
            assert_eq!(err(args).code, None, "mkdir's usage exit is its USAGE_EXIT");
        }
    }

    #[test]
    fn bad_modes_are_gnus_invalid_mode() {
        for spec in [
            "", "bogus", "u+x,", ",u+x", "9", "0758", "a+q", "u+x ", "17777", "177777",
        ] {
            // GNU: `error (EXIT_FAILURE, 0, "invalid mode %s", quote (specified_mode))`:
            // the message alone, exit 1, no "Try …" line.
            let e = err(&["-m", spec, "d"]);
            assert_eq!(e.message, format!("invalid mode ‘{spec}’"), "{spec:?}");
            assert!(!e.hint, "{spec:?}");
            assert_eq!(e.code, Some(1), "{spec:?}");
        }
        // the quoting is GNU's: ‘x’, with invalid bytes C-escaped
        assert_eq!(err(&["-m", "u+rw?x", "d"]).message, "invalid mode ‘u+rw?x’");
    }

    /// A mode specification with bytes that are not valid UTF-8 is not a mode, and the
    /// message carries the bytes (the reference prints `invalid mode ‘\303(’` for those).
    /// The golden harness passes UTF-8 arguments only (api-0.6), so this is checked here.
    #[test]
    fn a_mode_that_is_not_utf8_is_invalid() {
        use gvnix_applet_api::prelude::bstr::ByteSlice;
        for bytes in [
            b"u+\xc3(".as_slice(),
            b"\xff".as_slice(),
            b"a=rw\xc3".as_slice(),
        ] {
            let os = bytes.to_os_str().expect("os bytes");
            let m = command()
                .try_get_matches_from(["mkdir".as_ref(), "-m".as_ref(), os, "d".as_ref()])
                .expect("clap takes any bytes as the value of -m");
            let e = parse(&m, &ctx_for(&[])).expect_err("invalid mode");
            assert_eq!(e.code, Some(1));
            assert!(!e.hint);
            assert!(e.message.starts_with("invalid mode ‘"), "{:?}", e.message);
        }
    }

    #[test]
    fn out_of_scope_options_are_refused() {
        // Spec card §3: `-Z` and `--context`.
        for args in [
            vec!["-Z", "d"],
            vec!["--context=x", "d"],
            vec!["--context", "d"],
            vec!["-p", "-Z", "d"],
        ] {
            let e = err(&args);
            let want = if args.iter().any(|a| a.starts_with("--context")) {
                "option '--context' is not supported by gvnix yet"
            } else {
                "option '-Z' is not supported by gvnix yet"
            };
            assert_eq!(e.message, want, "{args:?}");
        }
    }

    /// The options `--help` lists (G11): every in-scope one, plus the refused ones.
    #[test]
    fn help_lists_every_option() {
        let h = command().render_help().to_string();
        for want in [
            "-m, --mode <MODE>",
            "-p, --parents",
            "-v, --verbose",
            "-Z",
            "--context",
            "--help",
            "--version",
        ] {
            assert!(h.contains(want), "help must show {want:?}:\n{h}");
        }
    }
}
