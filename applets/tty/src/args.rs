use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2). Start `command()` from upstream `uu_app()`
// (`vendor/uutils-coreutils/src/uu/tty/src/tty.rs`, 08 §1.1 approach 3): upstream declares
// `-s, --silent` (alias `--quiet`), and relies on clap for `--help`/`--version`; GNU's
// texts are the reference's, so they are declared as in `applets/whoami` (long-only,
// `disable_help_flag`/`disable_version_flag`, GNU's wording — GNU's optstring is `"s"`, so
// `-h`/`-V` are invalid options, measured: `cargo xtask gnu-run tty -- -h`). Card §3: no
// flag is out of scope.
//
// The operands are GNU's `TTY_FAILURE` refusals. GNU 9.4's `tty.c` refuses every operand
// after its option loop:
//
//     if (optind < argc)
//       {
//         error (0, 0, _("extra operand %s"), quote (argv[optind]));
//         usage (TTY_FAILURE);
//       }
//
// Measured (reference image): `tty x` names the *first* operand (`extra operand ‘x’`),
// and both the operand refusal and an unknown option exit **2** (GNU's `TTY_FAILURE`,
// spec card §7 pitfall 4 — not 1 as in `whoami`), so `AppletImpl::USAGE_EXIT` is 2 here.
// Upstream's clap command declares no positional at all, so a bare clap error would
// quote the operand with straight quotes; the operand is declared here and refused in
// `parse()` with `quote_name(.., QuoteStyle::Locale)`, which is GNU's quoting in the
// reference's locale (`UPSTREAM.md`).
//
// A `--help`/`--version` anywhere wins over an operand, as GNU's permute does (measured:
// `tty x --help` prints the help): clap's `Help`/`Version` actions fire wherever the
// flag stands, so `parse()` never sees the operand then.

/// The ids are upstream's (`src/uu/tty/src/tty.rs` declares `silent`; `help`/`version`
/// are GNU's), plus the operand positional.
mod options {
    pub const SILENT: &str = "silent";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
    pub const OPERANDS: &str = "operands";
}

#[derive(Clone, Debug)]
pub struct TtyArgs {
    /// `-s, --silent, --quiet`: print nothing, only the exit status (card §2).
    pub silent: bool,
    /// `ParseCtx::stdin_tty`, carried from `parse()` into the args (spec card §1):
    /// `run()` passes it to `RunCtx::stdin_tty_name`, so a stage that reads a pipe or a
    /// `<` file is not on a terminal even when the process's stdin is one (pitfall 5).
    pub stdin_tty: bool,
    /// Always empty: `parse()` refuses any operand (`extra operand …`, spec card §7
    /// pitfall 4), so `run()` has nothing to consult. Kept so the parse tests can see
    /// what was accepted, and a future in-scope operand has a home (as in `applets/whoami`).
    pub operands: Vec<OsString>,
}

// upstream: src/uu/tty/src/tty.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uu_app`),
// adapted: upstream declares `-s/--silent` (alias `--quiet`) and leaves `--help`/`--version`
// to clap; GNU's texts are the reference's, so those two are declared as in
// `applets/whoami` (long-only, GNU's wording), and the operand positional is added only so
// `parse()` can print GNU's `extra operand` message with GNU's quoting — hidden from
// `--help`, which GNU's has no `Arguments` section for (measured: `cargo xtask gnu-run tty
// -- --help`). `quiet` is declared once, as upstream's `visible_alias`: it is accepted on
// the command line and listed in the help (G11), as GNU's `-s, --silent, --quiet` line has
// it.
pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("tty")
        .version(<crate::Tty as AppletImpl>::META.version)
        .about("Print the file name of the terminal connected to standard input.")
        .override_usage("tty [OPTION]...")
        .disable_help_flag(true)
        .disable_version_flag(true)
        // a repeated flag is one flag, and `--sil` abbreviates `--silent` (measured),
        // which `infer_long_args` gives.
        .args_override_self(true)
        .infer_long_args(true)
        .arg(
            Arg::new(SILENT)
                .short('s')
                .long(SILENT)
                // G11 wants every in-scope option in `--help`: GNU's own help line is
                // `-s, --silent, --quiet`, so the alias is listed as one. A plain
                // `.alias("quiet")` would accept the spelling without listing it (the G11
                // red of the first push); `.visible_alias` is the one declaration that
                // does both, so there is no second `.alias` here.
                .visible_alias("quiet")
                .action(ArgAction::SetTrue)
                .help("print nothing, only return an exit status"),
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
        // Hidden, as `applets/hostid` hides its operand positional: GNU `tty` takes no
        // operand and its `--help` has no `Arguments:` section (measured, GNU 9.4 in the
        // reference image). The positional is declared only so `parse()` can print GNU's
        // `extra operand ‘x’` with GNU's quoting instead of clap's.
        .arg(
            Arg::new(OPERANDS)
                .hide(true)
                .num_args(0..)
                .value_name("OPERAND")
                .value_parser(value_parser!(OsString)),
        )
}

pub fn parse(m: &clap::ArgMatches, c: &ParseCtx) -> Result<TtyArgs, UsageError> {
    use options::{OPERANDS, SILENT};
    let operands: Vec<OsString> = m
        .get_many::<OsString>(OPERANDS)
        .into_iter()
        .flatten()
        .cloned()
        .collect();
    // `tty.c`'s post-loop check, quoted in the header: any operand, named as the first
    // one, GNU's quoting, then the `Try` line and the applet's `USAGE_EXIT` (2, GNU's
    // `TTY_FAILURE`) — the `UsageError` the core prints in GNU's shape (04 §2).
    if let Some(extra) = operands.first() {
        return Err(UsageError::new(format!(
            "extra operand {}",
            quote_name(extra, QuoteStyle::Locale)
        )));
    }
    Ok(TtyArgs {
        silent: m.get_flag(SILENT),
        stdin_tty: c.stdin_tty,
        operands,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The core's path for these arguments: `parse` on the clap matches (as `applets/env`
    /// does for its own tests).
    fn parse_of(argv: &[&str]) -> Result<TtyArgs, UsageError> {
        let m = command()
            .try_get_matches_from(argv.iter().map(|s| s.to_string()))
            .map_err(|e| UsageError::new(e.to_string()))?;
        parse(&m, &ParseCtx::default())
    }

    /// No operand: the args carry nothing, and the flag is off. `--` leaves no operand.
    #[test]
    fn no_operand_is_accepted() {
        for argv in [vec!["tty"], vec!["tty", "--"]] {
            let a = parse_of(&argv).expect("parse");
            assert!(a.operands.is_empty(), "{argv:?}");
            assert!(!a.silent, "{argv:?}");
        }
    }

    /// Card §2: `-s`, `--silent`, `--quiet` and their unambiguous abbreviations all set
    /// the one flag (upstream's alias and GNU's wording).
    #[test]
    fn the_silent_spellings_all_set_the_flag() {
        for argv in [
            vec!["tty", "-s"],
            vec!["tty", "--silent"],
            vec!["tty", "--quiet"],
            vec!["tty", "--sil"],
            vec!["tty", "--qui"],
            vec!["tty", "-s", "-s"],
            vec!["tty", "-s", "--quiet"],
        ] {
            let a = parse_of(&argv).expect("parse");
            assert!(a.silent, "{argv:?}");
        }
    }

    /// `ParseCtx::stdin_tty` is carried into the args (spec card §1).
    #[test]
    fn stdin_tty_is_carried_from_the_parse_ctx() {
        let m = command()
            .try_get_matches_from(["tty".to_string()])
            .expect("clap");
        let a = parse(
            &m,
            &ParseCtx {
                stdin_tty: true,
                ..Default::default()
            },
        )
        .expect("parse");
        assert!(a.stdin_tty);
        let a = parse(&m, &ParseCtx::default()).expect("parse");
        assert!(!a.stdin_tty);
    }

    /// Spec card §7 pitfall 4: every operand is refused with GNU's message, naming the
    /// first one. The quoting glyph is the locale's (the reference container is C.UTF-8,
    /// where GNU's `quote` writes `‘x’`); the golden cases pin the bytes.
    #[test]
    fn an_operand_is_refused_with_gnus_message() {
        for (argv, named) in [
            (vec!["tty", "x"], "x"),
            (vec!["tty", "x", "y"], "x"),
            (vec!["tty", "/dev/pts/0", "extra"], "/dev/pts/0"),
            (vec!["tty", "--", "x"], "x"),
            (vec!["tty", "-"], "-"),
            (vec!["tty", ""], ""),
            (vec!["tty", "a b"], "a b"),
            (vec!["tty", "-s", "x"], "x"),
        ] {
            let e = parse_of(&argv).expect_err("refused");
            let want = quote_name(std::ffi::OsStr::new(named), QuoteStyle::Locale);
            assert_eq!(e.message, format!("extra operand {want}"), "{argv:?}");
            // the Try line and the applet's `USAGE_EXIT` (2, GNU's `TTY_FAILURE`) follow,
            // as GNU's `usage (TTY_FAILURE)` does (04 §2): nothing else is set on the error
            assert!(e.hint, "{argv:?}");
            assert_eq!(e.code, None, "{argv:?}");
        }
    }

    /// The help lists the in-scope options and no `Arguments:` section: the operand is
    /// refused, not offered, and GNU's measured `--help` (`cargo xtask gnu-run tty --
    /// --help`, 2026-12-06) has no such section. Without `.hide(true)` on the positional
    /// this fails with clap's `Arguments:` block. `--quiet` is in the help because G11
    /// wants every in-scope spelling listed, as GNU's `-s, --silent, --quiet` line has it.
    #[test]
    fn the_help_hides_the_operand_like_gnus_does() {
        let help = command().render_help().to_string();
        assert!(help.contains("--silent"), "{help}");
        assert!(help.contains("--quiet"), "{help}");
        assert!(help.contains("--help"), "{help}");
        assert!(help.contains("--version"), "{help}");
        assert!(!help.contains("Arguments:"), "{help}");
        assert!(!help.contains("OPERAND"), "{help}");
    }

    /// An operand with bytes that are not UTF-8 is still named, as the locale quotes it.
    #[test]
    fn an_operand_that_is_not_utf8_is_still_named() {
        use gvnix_applet_api::prelude::bstr::ByteSlice;
        let os = b"x\xeffr".to_os_str().expect("os bytes").to_os_string();
        let m = command()
            .try_get_matches_from(["tty".as_ref(), os.as_os_str()])
            .expect("clap takes any bytes as an operand");
        let e = parse(&m, &ParseCtx::default()).expect_err("refused");
        let want = quote_name(os.as_os_str(), QuoteStyle::Locale);
        assert_eq!(e.message, format!("extra operand {want}"));
    }
}
