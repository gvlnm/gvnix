use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2): `NAME…` (operands, at least one) and `-m, --mode=MODE`
// (the permission bits, `a=rw` − umask by default; symbolic modes are relative to `a=rw`,
// as GNU, and then the umask is not applied — card §2, and the core's mode parser as
// `mkdir`'s). Out of scope (spec card §3): `-Z` and `--context`, kept in `command()` so
// `--help` lists them and refused by `parse()` with `UsageError::unsupported`.
//
// The option table below is upstream's `uu_app()` (08 §1.1 approach 3) with changes, each
// marked where it is used:
//   * GNU's option order and wording instead of `uucore::translate!`. GNU's `--help`
//     lists `-m, --mode`, `-Z`, `--context[=CTX]`, `--help`, `--version` (measured:
//     `cargo xtask gnu-run mkfifo -- --help`); that is the order `command()` uses.
//   * clap's automatic `-h`/`-V` are off: GNU's optstring is `"m:Z"` (src/mkfifo.c), so
//     `mkfifo -h` is `invalid option -- 'h'` (measured: `cargo xtask gnu-run mkfifo -- -h`).
//   * the operands are not `.required(true)`: GNU's own message is `mkfifo: missing
//     operand` (measured), which `parse()` produces. Upstream's requirement is listed in
//     UPSTREAM.md.
//   * `-m` gains `allow_hyphen_values(true)`: glibc's `m:` takes a value that starts with
//     a dash (measured: `mkfifo -m -w p` makes the FIFO), as `mkdir`'s does.
//
// GNU's optstring has no leading `+`, so options are recognised after operands
// (`mkfifo a -m 600` sets the mode) — no `trailing_var_arg`, and the positional is a plain
// value (measured: `cargo xtask gnu-run mkfifo -- a1 -m 600`).

/// The option ids, as in upstream `src/uu/mkfifo/src/mkfifo.rs` (`mod options`); `HELP` and
/// `VERSION` are ours (upstream takes them from clap).
mod options {
    pub const MODE: &str = "mode";
    pub const SECURITY_CONTEXT: &str = "z";
    pub const CONTEXT: &str = "context";
    pub const FIFO: &str = "fifo";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

#[derive(Clone, Debug)]
pub struct MkfifoArgs {
    /// `-m MODE` as typed, syntax-checked. `None` means the default `a=rw - umask`.
    /// The value of the mode is computed in `run()`: it needs the run's umask, which
    /// `parse()` is not given.
    pub mode: Option<String>,
    /// The NAME operands, in order.
    pub operands: Vec<OsString>,
}

/// The mode `parse_gnu_mode_bits` is called with: `a=rw`, the FIFO default of GNU's
/// `calculate_mode` (`mode = 0666`, src/mkfifo.c) and of spec card §2.
pub const FIFO_BASE: u32 = 0o666;

/// The file permission bits: GNU refuses a mode specification that names anything else,
/// the special bits included (`mkfifo: mode must specify only file permission bits`,
/// measured for `-m 1777`, `-m 2755`, `-m 4755`, `-m 07777`, `-m +t`, `-m u+s`).
const PERMISSION_BITS: u32 = 0o777;

pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("mkfifo")
        // the version clap prints for `--version`; the core sets the same on its copy of
        // the command (crates/gvnix-applet-api/src/registry.rs), and clap's
        // `ArgAction::Version` debug-asserts that it is present.
        .version(<crate::Mkfifo as AppletImpl>::META.version)
        .about("Create named pipes (FIFOs) with the given NAMEs.")
        .override_usage("mkfifo [OPTION]... NAME...")
        .disable_help_flag(true)
        .disable_version_flag(true)
        // GNU accepts a repeated option (`mkfifo -m 600 -m 700 p` is `-m 700`), as
        // upstream's `overrides_with(MODE)` does; `args_override_self` does it for all.
        .args_override_self(true)
        .infer_long_args(true)
        // GNU's `--help` order: -m, -Z, --context[=CTX], --help, --version (measured).
        .arg(
            Arg::new(MODE)
                .short('m')
                .long(MODE)
                .value_name("MODE")
                .allow_hyphen_values(true)
                .num_args(1)
                .value_parser(value_parser!(OsString))
                .help("set file permission bits to MODE, not a=rw - umask"),
        )
        .arg(
            Arg::new(SECURITY_CONTEXT)
                .short('Z')
                .action(ArgAction::SetTrue)
                .help("set the SELinux security context to default type"),
        )
        // GNU's `--context[=CTX]` (longopts, src/mkfifo.c): the value is optional.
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
            Arg::new(FIFO)
                .action(ArgAction::Append)
                .num_args(1..)
                .value_parser(value_parser!(OsString))
                .value_hint(clap::ValueHint::AnyPath),
        )
}

/// `-m MODE` is validated here so that a bad mode is reported before any FIFO is made,
/// as GNU does (spec card §7 pitfall 3; measured: `mkfifo -m 1777 -Z p` refuses before
/// touching `p`). GNU prints `mkfifo: invalid mode` with the specification **not** quoted
/// (unlike `mkdir`, measured) and `mkfifo: mode must specify only file permission bits`
/// for a specification naming the special bits; both are `die()`s: one line, exit 1, no
/// "Try 'mkfifo --help'" line.
fn mode_spec(m: &ArgMatches) -> Result<Option<String>, UsageError> {
    let Some(os) = m.get_one::<OsString>(options::MODE) else {
        return Ok(None);
    };
    // GNU: `die (EXIT_FAILURE, 0, _("invalid mode"))` — the message alone.
    let bad = || UsageError::fatal("invalid mode", 1);
    // A mode specification is ASCII, so bytes that are not valid UTF-8 are not a mode;
    // the message does not carry them either (GNU prints none).
    let Some(spec) = os.to_str() else {
        return Err(bad());
    };
    // The umask cannot add bits a specification does not name, so the syntax and the
    // special-bit refusal are the same whatever the run's umask is.
    let g = parse_gnu_mode_bits(spec, FIFO_BASE, 0).map_err(|_| bad())?;
    if g.mode & !PERMISSION_BITS != 0 {
        return Err(UsageError::fatal(
            "mode must specify only file permission bits",
            1,
        ));
    }
    Ok(Some(spec.to_owned()))
}

pub fn parse(m: &ArgMatches, _: &ParseCtx) -> Result<MkfifoArgs, UsageError> {
    use options::*;
    // Spec card §3: out of scope, refused rather than half-implemented.
    if m.get_flag(SECURITY_CONTEXT) {
        return Err(UsageError::unsupported("-Z"));
    }
    if m.contains_id(CONTEXT) {
        return Err(UsageError::unsupported("--context"));
    }
    let operands: Vec<OsString> = m
        .get_many::<OsString>(FIFO)
        .map(|v| v.cloned().collect())
        .unwrap_or_default();
    if operands.is_empty() {
        // GNU answers `missing operand` + the Try line before it looks at the mode
        // (measured: `mkfifo -m bogus` is `missing operand`, not `invalid mode`).
        return Err(UsageError::new("missing operand"));
    }
    Ok(MkfifoArgs {
        mode: mode_spec(m)?,
        operands,
    })
}

#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "mkfifo".into(),
        args: args.iter().map(OsString::from).collect(),
        ..Default::default()
    }
}

#[cfg(test)]
pub(crate) fn matches_for(args: &[&str]) -> ArgMatches {
    command()
        .try_get_matches_from(std::iter::once("mkfifo").chain(args.iter().copied()))
        .unwrap_or_else(|e| panic!("clap must accept {args:?}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> MkfifoArgs {
        parse(&matches_for(args), &ctx_for(args)).expect("parse")
    }

    fn err(args: &[&str]) -> UsageError {
        parse(&matches_for(args), &ctx_for(args)).expect_err("usage error")
    }

    /// G3 item 1: every in-scope flag, alone, long, with `=`, abbreviated.
    #[test]
    fn the_in_scope_flags() {
        let a = p(&["d"]);
        assert_eq!(a.mode, None);
        assert_eq!(a.operands, [OsString::from("d")]);
        assert_eq!(p(&["-m", "600", "d"]).mode.as_deref(), Some("600"));
        assert_eq!(p(&["-m600", "d"]).mode.as_deref(), Some("600"));
        assert_eq!(
            p(&["--mode=600", "d"]).mode.as_deref(),
            Some("600"),
            "long option with `=`"
        );
        assert_eq!(
            p(&["--mode", "a=rw,u+x", "d"]).mode.as_deref(),
            Some("a=rw,u+x"),
            "long option with a separate value"
        );
        assert_eq!(p(&["--mo", "600", "d"]).mode.as_deref(), Some("600"));
        // a repeated option is the last one
        assert_eq!(
            p(&["-m", "600", "-m", "700", "d"]).mode.as_deref(),
            Some("700")
        );
        // `-m` takes a value that starts with a dash, as glibc does for `m:`
        assert_eq!(p(&["-m", "-w", "d"]).mode.as_deref(), Some("-w"));
    }

    #[test]
    fn options_after_operands_are_still_options() {
        // GNU's optstring has no `+`, so `mkfifo a -m 600` sets the mode (measured).
        let a = p(&["a", "-m", "600"]);
        assert_eq!(a.mode.as_deref(), Some("600"));
        assert_eq!(a.operands, [OsString::from("a")]);
        // `--` ends the options; what follows is an operand
        let a = p(&["--", "-m"]);
        assert_eq!(a.mode, None);
        assert_eq!(a.operands, [OsString::from("-m")]);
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
        let a = p(&["a", "--", "-x"]);
        assert_eq!(a.operands, [OsString::from("a"), OsString::from("-x")]);
    }

    #[test]
    fn no_operand_is_gnus_missing_operand() {
        for args in [
            &[][..],
            &["-m", "600"][..],
            &["-m", "bogus"][..],
            &["-m", "1777"][..],
            &["--"][..],
        ] {
            assert_eq!(err(args).message, "missing operand", "{args:?}");
            assert!(err(args).hint, "GNU adds the Try line");
            assert_eq!(
                err(args).code,
                None,
                "mkfifo's usage exit is its USAGE_EXIT"
            );
        }
    }

    /// GNU: `die (EXIT_FAILURE, 0, _("invalid mode"))` — the message alone, the
    /// specification **not** quoted (unlike `mkdir`), exit 1, no "Try" line (measured).
    #[test]
    fn bad_modes_are_gnus_invalid_mode() {
        for spec in [
            "", "bogus", "u+x,", ",u+x", "9", "0999", "0758", "a+q", "u+x ", "17777", "177777",
            "1999", "X",
        ] {
            let e = err(&["-m", spec, "d"]);
            assert_eq!(e.message, "invalid mode", "{spec:?}");
            assert!(!e.hint, "{spec:?}");
            assert_eq!(e.code, Some(1), "{spec:?}");
        }
    }

    /// A specification naming the special bits: GNU refuses it before any FIFO is made
    /// (measured: `-m 1777`, `-m 2755`, `-m 4755`, `-m +t`, `-m u+s`, `-m 07777`).
    #[test]
    fn special_bits_are_refused() {
        for spec in ["1777", "2755", "4755", "07777", "+t", "u+s", "g+s", "a+t"] {
            let e = err(&["-m", spec, "d"]);
            assert_eq!(
                e.message, "mode must specify only file permission bits",
                "{spec:?}"
            );
            assert!(!e.hint, "{spec:?}");
            assert_eq!(e.code, Some(1), "{spec:?}");
        }
    }

    /// A mode specification with bytes that are not valid UTF-8 is not a mode; the
    /// message does not carry the bytes (GNU prints none). The golden harness passes
    /// UTF-8 arguments only (api-0.6), so this is checked here.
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
                .try_get_matches_from(["mkfifo".as_ref(), "-m".as_ref(), os, "d".as_ref()])
                .expect("clap takes any bytes as the value of -m");
            let e = parse(&m, &ctx_for(&[])).expect_err("invalid mode");
            assert_eq!(e.message, "invalid mode");
            assert_eq!(e.code, Some(1));
            assert!(!e.hint);
        }
    }

    #[test]
    fn out_of_scope_options_are_refused() {
        // Spec card §3: `-Z` and `--context`.
        for args in [
            vec!["-Z", "d"],
            vec!["--context=x", "d"],
            vec!["--context", "d"],
            vec!["-m", "600", "-Z", "d"],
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
            "-Z",
            "--context",
            "--help",
            "--version",
        ] {
            assert!(h.contains(want), "help must show {want:?}:\n{h}");
        }
    }
}
