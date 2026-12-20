use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2). Start `command()` from upstream `uu_app()`
// (`vendor/uutils-coreutils/src/uu/whoami/src/whoami.rs`, 08 §1.1 approach 3): the option
// set is GNU's whole one — `--help`, `--version` — and both are declared long-only, as
// GNU's option table has no `h` or `V` (measured: `cargo xtask gnu-run whoami -- -h` →
// `invalid option -- 'h'`). Card §3: no flag is out of scope.
//
// The operands are the interesting argument. GNU 9.4's `whoami.c` refuses *every* operand
// after its option loop:
//
//     if (optind < argc)
//       {
//         error (0, 0, _("extra operand %s"), quote (argv[optind]));
//         usage (EXIT_FAILURE);
//       }
//
// Measured (reference image): `whoami x` and `whoami x y` both name the *first* operand
// (`extra operand ‘x’`), `whoami -- x` names `x`, and `-x` before an operand still wins
// (`invalid option -- 'x'`). Upstream's clap command declares no positional at all, so a
// bare clap error would quote the operand with straight quotes; the operand is declared
// here and refused in `parse()` with `quote_name(.., QuoteStyle::Locale)`, which is GNU's
// quoting in the reference's locale (spec card §7 pitfall 2, `UPSTREAM.md`).
//
// A `--help`/`--version` anywhere wins over an operand, as GNU's permute does (measured:
// `whoami x --help` prints the help): clap's `Help`/`Version` actions fire wherever the
// flag stands, so `parse()` never sees the operand then.

/// The ids are upstream's (`src/uu/whoami/src/whoami.rs` declares none of its own; these
/// are GNU's `long_options`), plus the operand positional.
mod options {
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
    pub const OPERANDS: &str = "operands";
}

#[derive(Clone, Debug)]
pub struct WhoamiArgs {
    /// Always empty: `parse()` refuses any operand (`extra operand …`, spec card §7
    /// pitfall 2), so `run()` has nothing to consult. Kept so the parse tests can see
    /// what was accepted, and a future in-scope operand has a home.
    pub operands: Vec<OsString>,
}

// upstream: src/uu/whoami/src/whoami.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uu_app`),
// adapted: upstream declares no positional and lets clap answer `--help`/`--version`;
// GNU's texts are the reference's, so the flags are declared as in `applets/id`
// (long-only, `disable_help_flag`/`disable_version_flag`, GNU's wording). The operand
// positional is added only so `parse()` can print GNU's `extra operand` message with GNU's
// quoting; clap's own answer for an undeclared positional would not be GNU's.
pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("whoami")
        .version(<crate::Whoami as AppletImpl>::META.version)
        .about(
            "Print the user name associated with the current effective user ID.\n\
             Same as id -un.",
        )
        .override_usage("whoami [OPTION]...")
        .disable_help_flag(true)
        .disable_version_flag(true)
        // a repeated flag is one flag, and `--vers` abbreviates `--version` (measured),
        // which `infer_long_args` gives.
        .args_override_self(true)
        .infer_long_args(true)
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
            Arg::new(OPERANDS)
                .num_args(0..)
                .value_name("OPERAND")
                .value_parser(value_parser!(OsString)),
        )
}

pub fn parse(m: &clap::ArgMatches, _: &ParseCtx) -> Result<WhoamiArgs, UsageError> {
    use options::OPERANDS;
    let operands: Vec<OsString> = m
        .get_many::<OsString>(OPERANDS)
        .into_iter()
        .flatten()
        .cloned()
        .collect();
    // `whoami.c`'s post-loop check, quoted in the header: any operand, named as the first
    // one, GNU's quoting, then the `Try` line and `USAGE_EXIT` (1) — the `UsageError` the
    // core prints in GNU's shape (04 §2).
    if let Some(extra) = operands.first() {
        return Err(UsageError::new(format!(
            "extra operand {}",
            quote_name(extra, QuoteStyle::Locale)
        )));
    }
    Ok(WhoamiArgs { operands })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The core's path for these arguments: `parse` on the clap matches (as `applets/env`
    /// does for its own tests).
    fn parse_of(argv: &[&str]) -> Result<WhoamiArgs, UsageError> {
        let m = command()
            .try_get_matches_from(argv.iter().map(|s| s.to_string()))
            .map_err(|e| UsageError::new(e.to_string()))?;
        parse(&m, &ParseCtx::default())
    }

    /// No operand: the args carry nothing, as `run()` expects. `--` leaves no operand.
    #[test]
    fn no_operand_is_accepted() {
        for argv in [vec!["whoami"], vec!["whoami", "--"]] {
            let a = parse_of(&argv).expect("parse");
            assert!(a.operands.is_empty(), "{argv:?}");
        }
    }

    /// Spec card §7 pitfall 2: every operand is refused with GNU's message, naming the
    /// first one. The quoting glyph is the locale's (the reference container is C.UTF-8,
    /// where GNU's `quote` writes `‘x’`); the golden cases pin the bytes.
    #[test]
    fn an_operand_is_refused_with_gnus_message() {
        for (argv, named) in [
            (vec!["whoami", "x"], "x"),
            (vec!["whoami", "x", "y"], "x"),
            (vec!["whoami", "ubuntu", "extra"], "ubuntu"),
            (vec!["whoami", "--", "x"], "x"),
            (vec!["whoami", "-"], "-"),
            (vec!["whoami", ""], ""),
            (vec!["whoami", "a b"], "a b"),
        ] {
            let e = parse_of(&argv).expect_err("refused");
            let want = quote_name(std::ffi::OsStr::new(named), QuoteStyle::Locale);
            assert_eq!(e.message, format!("extra operand {want}"), "{argv:?}");
            // the Try line and the applet's `USAGE_EXIT` (1) follow, as GNU's `usage`
            // does (04 §2): nothing else is set on the error
            assert!(e.hint, "{argv:?}");
            assert_eq!(e.code, None, "{argv:?}");
        }
    }

    /// An operand with bytes that are not UTF-8 is still named, as the locale quotes it.
    #[test]
    fn an_operand_that_is_not_utf8_is_still_named() {
        use gvnix_applet_api::prelude::bstr::ByteSlice;
        let os = b"x\xeffr".to_os_str().expect("os bytes").to_os_string();
        let m = command()
            .try_get_matches_from(["whoami".as_ref(), os.as_os_str()])
            .expect("clap takes any bytes as an operand");
        let e = parse(&m, &ParseCtx::default()).expect_err("refused");
        let want = quote_name(os.as_os_str(), QuoteStyle::Locale);
        assert_eq!(e.message, format!("extra operand {want}"));
    }
}
