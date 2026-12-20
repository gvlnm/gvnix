use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2). `command()` starts from upstream `uu_app()`
// (`src/uu/tr/src/tr.rs`), with the long options in GNU `tr.c` `long_options` order so the
// core's ambiguity messages list them as glibc does:
//   -c, -C, --complement     use the complement of SET1
//   -d, --delete             delete characters in SET1, do not translate
//   -s, --squeeze-repeats    replace each sequence of a repeated character …
//   -t, --truncate-set1      first truncate SET1 to length of SET2
//       --help               display this help and exit
//       --version            output version information and exit
//   SET1 [SET2]              operands
// Out of scope: none (spec card §3) — every GNU option for this command is above.
//
// GNU's optstring is `+cdst`: the leading `+` stops option parsing at the first operand, so
// `tr a-z -d` takes `-d` as SET2 (upstream's `test_delete_afterwards_is_not_flag`, §7.1).
// clap has no `+`; `trailing_var_arg(true)` on the command *and* on the SETS positional is
// what the core's option table reads as glibc's `+` (`OptTable::is_require_order`,
// crates/gvnix-applet-api/src/getopt.rs; 04 §2), the same arrangement `basename` uses. So
// every glibc option message comes from the core, and `parse()` only judges what it is left:
// the operand count, which is GNU's own check (`src/tr.c` after `getopt_long`).
//
// GNU has no short form of `--help`/`--version` (`tr -h` is `invalid option -- 'h'`, proven
// with `cargo xtask gnu-run tr -- -h`), so clap's automatic `-h`/`-V` flags are disabled and
// the two long options are declared as ordinary flags with the ids `help`/`version`.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrArgs {
    /// `-c`/`-C`/`--complement`.
    pub complement: bool,
    /// `-d`/`--delete`.
    pub delete: bool,
    /// `-s`/`--squeeze-repeats`.
    pub squeeze: bool,
    /// `-t`/`--truncate-set1`.
    pub truncate_set1: bool,
    /// SET1 and, when given, SET2 — exactly as typed, never parsed here (a set is a language
    /// of its own and expanding it belongs to `run`, where GNU's errors are reported without
    /// a "Try …" line). Never empty: `parse()` applies GNU's operand checks.
    pub sets: Vec<OsString>,
    /// Set instead when `--help` or `--version` was given as an option: GNU prints it and
    /// exits 0 without looking at the operands.
    pub display: Option<Display>,
}

/// What a `--help`/`--version` option asks for (glibc handles both inside the option loop,
/// so they win over the operand checks and over anything that follows them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

// upstream: src/uu/tr/src/tr.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`mod options`) —
// the same ids, so `command()`/`parse()` read as upstream's. `HELP` and `VERSION` are ours:
// upstream gets those from clap.
mod options {
    pub const COMPLEMENT: &str = "complement";
    pub const DELETE: &str = "delete";
    pub const SQUEEZE: &str = "squeeze-repeats";
    pub const TRUNCATE_SET1: &str = "truncate-set1";
    pub const AIX_COMPAT: &str = "aix-compat";
    pub const SETS: &str = "sets";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

// upstream: src/uu/tr/src/tr.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uu_app`),
// adapted: the ids of the four flags, their short/long names and `infer_long_args(true)` /
// `trailing_var_arg(true)` are kept exactly; `visible_short_alias('C')` is kept, so `-C` is
// GNU's documented alias. Changed (each change is `gvnix:` below): no uucore (04 §1), so no
// `translate!()`/`crate_version!()`/`format_usage!()` — the help text is GNU's English
// wording; `overrides_with` per flag is replaced by `args_override_self(true)`, which also
// covers a flag repeated in a cluster (`-ss`, upstream's `test_squeeze_multi`); the SETS
// positional is optional, because GNU's message for the operand count is `parse()`'s, not
// clap's; and `--help`/`--version` are declared as flags (see the note at the top).
pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("tr")
        .about("Translate, squeeze, and/or delete characters from standard input, writing to standard output.")
        .override_usage("tr [OPTION]... SET1 [SET2]")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .args_override_self(true)
        .infer_long_args(true)
        .trailing_var_arg(true)
        .arg(
            Arg::new(COMPLEMENT)
                .short('c')
                .visible_short_alias('C') // gvnix: kept from upstream; GNU documents -C too
                .long(COMPLEMENT)
                .help("use the complement of SET1")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(DELETE)
                .short('d')
                .long(DELETE)
                .help("delete characters in SET1, do not translate")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(SQUEEZE)
                .short('s')
                .long(SQUEEZE)
                .help(
                    "replace each sequence of a repeated character that is listed \
                     in the last specified SET, with a single occurrence of that character",
                )
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(TRUNCATE_SET1)
                .short('t')
                .long(TRUNCATE_SET1)
                .help("first truncate SET1 to length of SET2")
                .action(ArgAction::SetTrue),
        )
        // gvnix: the reference's undocumented `-A` — its short option string is `"+AcCdst"`
        // (tr.c:1695) and its case is "Undocumented option, for compatibility with AIX"
        // (tr.c:1699-1703), which only calls `setlocale (LC_COLLATE, "C")` and
        // `setlocale (LC_CTYPE, "C")`. The project pins one locale and ignores `LC_*`
        // (04 §7), so it is accepted and does nothing — see the approved deviations in
        // NOTES.md. Hidden, so it stays out of `--help` as it is out of GNU's; it has no
        // `.long(..)`, so `--A` is not a long option and stays "unrecognized option", as in
        // GNU; and upstream has no `-A` at all (UPSTREAM.md).
        .arg(
            Arg::new(AIX_COMPAT)
                .short('A')
                .action(ArgAction::SetTrue)
                .hide(true),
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
        // gvnix: `num_args(1..)` becomes an optional `Append` positional: with GNU's optstring
        // every non-option word is SET1/SET2/extra, and the count is judged by `parse()`.
        .arg(
            Arg::new(SETS)
                .action(ArgAction::Append)
                .value_parser(value_parser!(OsString))
                .trailing_var_arg(true)
                .hide(true),
        )
}

/// The text of `tr --help` (stdout, exit 0). G11 asks for every in-scope option to be
/// listed, not for GNU's bytes; the option rows follow GNU's wording.
pub fn help_text() -> String {
    command().render_help().to_string()
}

/// The text of `tr --version` (stdout, exit 0). GNU prints its package and copyright; gvnix
/// names itself, as the `dirname` and `basename` applets do.
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Tr as gvnix_applet_api::AppletImpl>::META)
}

// upstream: src/uu/tr/src/tr.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uumain`'s flag
// read-out and the five operand checks), adapted: the result goes in `TrArgs`; the
// `UUsageError`s become `UsageError`s whose text is GNU 9.4's exactly (measured with
// `cargo xtask gnu-run tr`), because the core adds the program name, the "Try …" line and
// the exit code; and `quote()`/`quoteaf()` become `quote_name(.., Locale)`, which quotes an
// `OsString` operand as GNU does — including one that is not valid UTF-8.
pub fn parse(m: &ArgMatches, _: &ParseCtx) -> Result<TrArgs, UsageError> {
    use options::*;
    // glibc prints `--help`/`--version` from inside the option loop and exits, before it
    // looks at the operands; since api-0.4 the core ends option processing there too, so
    // clap only sees the arguments up to that option.
    let display = if m.get_flag(HELP) {
        Some(Display::Help)
    } else if m.get_flag(VERSION) {
        Some(Display::Version)
    } else {
        None
    };
    if let Some(d) = display {
        return Ok(TrArgs {
            complement: false,
            delete: false,
            squeeze: false,
            truncate_set1: false,
            sets: Vec::new(),
            display: Some(d),
        });
    }
    // `-A` sets the reference's locale to "C" and changes nothing else (see `command()`);
    // this applet reads no locale, so the flag is accepted and discarded here.
    let _ = m.get_flag(AIX_COMPAT);
    let a = TrArgs {
        complement: m.get_flag(COMPLEMENT),
        delete: m.get_flag(DELETE),
        squeeze: m.get_flag(SQUEEZE),
        truncate_set1: m.get_flag(TRUNCATE_SET1),
        sets: m
            .get_many::<OsString>(SETS)
            .map(|v| v.cloned().collect())
            .unwrap_or_default(),
        display: None,
    };
    // GNU's operand checks, in its order (`tr.c`, after `getopt_long`). `argc` here is the
    // number of SET operands.
    if a.sets.is_empty() {
        // tr: missing operand
        return Err(UsageError::new("missing operand"));
    }
    if !(a.delete || a.squeeze) && a.sets.len() == 1 {
        return Err(UsageError::new(format!(
            "missing operand after {}\nTwo strings must be given when translating.",
            quote_name(&a.sets[0], QuoteStyle::Locale)
        )));
    }
    if a.delete && a.squeeze && a.sets.len() == 1 {
        // GNU's wording, not upstream's ("… when deleting and squeezing."):
        // `cargo xtask gnu-run tr -- -ds a-z`
        return Err(UsageError::new(format!(
            "missing operand after {}\nTwo strings must be given when both deleting \
             and squeezing repeats.",
            quote_name(&a.sets[0], QuoteStyle::Locale)
        )));
    }
    if a.sets.len() > 1 {
        if a.delete && !a.squeeze {
            return Err(UsageError::new(format!(
                "extra operand {}\nOnly one string may be given when deleting without \
                 squeezing repeats.",
                quote_name(&a.sets[1], QuoteStyle::Locale)
            )));
        }
        if a.sets.len() > 2 {
            return Err(UsageError::new(format!(
                "extra operand {}",
                quote_name(&a.sets[2], QuoteStyle::Locale)
            )));
        }
    }
    Ok(a)
}

/// What the core hands `parse()`: the arguments of this invocation (04 §8; api-0.4 also ends
/// them at a `--help`/`--version`). `parse()` does not read them: every option in what it is
/// given is already validated. The tests build a `ParseCtx` the way the core does.
#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "tr".into(),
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
        .try_get_matches_from(std::iter::once("tr").chain(args.iter().copied()))
        .unwrap_or_else(|e| panic!("clap must accept {args:?}: {e}"))
}

/// The SET operands as clap splits them, before `parse()` applies GNU's operand checks —
/// for the tests that are about the split (the `+` optstring), not about the count.
#[cfg(test)]
pub(crate) fn raw_sets(args: &[&str]) -> Vec<OsString> {
    matches_for(args)
        .get_many::<OsString>(options::SETS)
        .map(|v| v.cloned().collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> TrArgs {
        parse(&matches_for(args), &ctx_for(args)).expect("parse")
    }

    /// The usage error `parse()` produces for these arguments.
    fn err(args: &[&str]) -> UsageError {
        parse(&matches_for(args), &ctx_for(args)).expect_err("usage error")
    }

    /// A whole in-process invocation: the core's option check, then clap, then `parse()` and
    /// `run()` (04 §2).
    fn r(args: &[&str]) -> gvnix_applet_api::testing::RunOutput {
        gvnix_applet_api::testing::run::<crate::Tr>(args, b"")
    }

    /// G3 item 1: every in-scope flag alone, in a cluster, repeated, abbreviated; and the
    /// `+` optstring, which makes an option-looking word after an operand an operand.
    #[test]
    fn flags_in_every_form_gnu_allows() {
        for f in ["-c", "-C", "--complement", "--complem", "--c"] {
            let a = p(&[f, "a", "b"]);
            assert!(a.complement, "{f}");
            assert!(!a.delete && !a.squeeze && !a.truncate_set1, "{f}");
        }
        for f in ["-d", "--delete", "--del", "--d"] {
            assert!(p(&[f, "a"]).delete, "{f}");
        }
        for f in ["-s", "--squeeze-repeats", "--squeeze", "--sq"] {
            assert!(p(&[f, "a"]).squeeze, "{f}");
        }
        for f in ["-t", "--truncate-set1", "--truncate", "--tr"] {
            assert!(p(&[f, "a", "b"]).truncate_set1, "{f}");
        }
        // clusters and repeats (upstream `test_delete_multi`, `test_squeeze_multi`,
        // `test_complement_multi_early`, `test_truncate_multi`)
        assert!(p(&["-cdst", "a", "b"]).delete);
        let a = p(&["-cdst", "a", "b"]);
        assert!(a.complement && a.delete && a.squeeze && a.truncate_set1);
        assert!(p(&["-cc", "a", "b"]).complement);
        assert!(p(&["-c", "-c", "a", "b"]).complement);
        assert!(p(&["-scsc", "a-z"]).squeeze && p(&["-scsc", "a-z"]).complement);
        assert!(p(&["-ss", "-s", "a-z"]).squeeze);
        assert!(p(&["-tt", "-t", "abc", "xy"]).truncate_set1);
    }

    /// The reference's undocumented `-A` (tr.c:1699-1703, "for compatibility with AIX"),
    /// which only sets its locale to "C": accepted alone, in clusters, with every other
    /// flag, and changing nothing else. It is not in `--help`, and `--A` is not a long
    /// option (measured against GNU: `unrecognized option '--A'`).
    #[test]
    fn the_undocumented_a_flag_is_accepted_and_changes_nothing() {
        assert_eq!(raw_sets(&["-A", "a-c", "x-z"]), vec!["a-c", "x-z"]);
        let a = p(&["-A", "a-c", "x-z"]);
        assert!(!a.complement && !a.delete && !a.squeeze && !a.truncate_set1);
        // two SET operands, unless `-d` is in the cluster without `-s` (then GNU asks for
        // one), which is a rule about the operands and not about `-A`
        for f in [
            "-A", "-cA", "-Ac", "-sA", "-tA", "-Acs", "-csAt", "-AA", "-Acds",
        ] {
            let a = p(&[f, "a", "b"]);
            assert_eq!(a.complement, f.contains('c'), "{f}");
            assert_eq!(a.delete, f.contains('d'), "{f}");
            assert_eq!(a.squeeze, f.contains('s'), "{f}");
            assert_eq!(a.truncate_set1, f.contains('t'), "{f}");
        }
        for f in ["-dA", "-Ad"] {
            let a = p(&[f, "a"]);
            assert!(a.delete, "{f}");
            assert!(!a.complement && !a.squeeze && !a.truncate_set1, "{f}");
        }
        // the reference does not document it, and neither do we
        assert!(!help_text().contains("-A"), "--help must not list -A");
        // `--A` stays an unrecognized long option, as glibc reports it
        assert_eq!(
            String::from_utf8_lossy(&r(&["--A", "a", "b"]).stderr),
            "tr: unrecognized option '--A'\nTry 'tr --help' for more information.\n"
        );
    }

    #[test]
    fn sets_are_kept_as_typed_in_order() {
        assert_eq!(raw_sets(&["a-z", "A-Z"]), vec!["a-z", "A-Z"]);
        assert_eq!(raw_sets(&["", "x"]), vec!["", "x"]);
        assert_eq!(raw_sets(&["[:lower:]", "[:upper:]"]).len(), 2);
        assert_eq!(p(&["a-z", "A-Z"]).sets, vec!["a-z", "A-Z"]);
        // `--` ends option processing; a later `--` is part of a set
        assert_eq!(raw_sets(&["--", "-d"]), vec!["-d"]);
        assert_eq!(raw_sets(&["--", "-d", "-c"]), vec!["-d", "-c"]);
        assert!(!p(&["--", "-d", "-c"]).delete);
    }

    /// The `+` of GNU's optstring `+cdst`: nothing after the first operand is an option
    /// (upstream `test_delete_afterwards_is_not_flag`, `test_complement_afterwards_is_not_flag`,
    /// `test_delete_late`, `test_complement_multi_middle`/`_late`).
    #[test]
    fn an_option_after_an_operand_is_a_set() {
        assert_eq!(raw_sets(&["a-z", "-d"]), vec!["a-z", "-d"]);
        assert!(!p(&["a-z", "-d"]).delete);
        assert_eq!(raw_sets(&["a", "X", "-c"]), vec!["a", "X", "-c"]);
        assert_eq!(raw_sets(&["-c", "a", "-c", "X"]), vec!["a", "-c", "X"]);
        assert_eq!(raw_sets(&["-d", "a-z", "-d"]), vec!["a-z", "-d"]);
        // and the reference then treats those words as sets: `tr a -x` maps `a` to `-`
        let out = gvnix_applet_api::testing::run::<crate::Tr>(&["a", "-x"], b"a\n");
        assert_eq!(out.code, 0, "{:?}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(out.stdout, b"-\n");
    }

    #[test]
    fn the_operand_checks_are_gnu_words() {
        // measured with `cargo xtask gnu-run tr` for each of these
        assert_eq!(err(&[]).message, "missing operand");
        assert_eq!(err(&["-c"]).message, "missing operand");
        assert_eq!(err(&["--"]).message, "missing operand");
        assert_eq!(
            err(&["abc"]).message,
            "missing operand after ‘abc’\nTwo strings must be given when translating."
        );
        assert_eq!(
            err(&[""]).message,
            "missing operand after ‘’\nTwo strings must be given when translating."
        );
        assert_eq!(
            err(&["-ds", "a-z"]).message,
            "missing operand after ‘a-z’\nTwo strings must be given when both deleting \
             and squeezing repeats."
        );
        assert_eq!(
            err(&["-d", "a-z", "A-Z"]).message,
            "extra operand ‘A-Z’\nOnly one string may be given when deleting without \
             squeezing repeats."
        );
        assert_eq!(
            err(&["-d", "a-z", "A-Z", "more"]).message,
            "extra operand ‘A-Z’\nOnly one string may be given when deleting without \
             squeezing repeats."
        );
        assert_eq!(
            err(&["a-z", "A-Z", "extra"]).message,
            "extra operand ‘extra’"
        );
        assert_eq!(err(&["-s", "a", "b", "c"]).message, "extra operand ‘c’");
        assert_eq!(err(&["-ds", "a", "b", "c"]).message, "extra operand ‘c’");
    }

    /// The usage errors the *core* prints, at run level: GNU's words, GNU's exit code (1 for
    /// `tr`, which is why `USAGE_EXIT` stays at its default).
    #[test]
    fn option_errors_are_gnu_words_at_run_level() {
        for (args, want) in [
            (vec!["-h"], "invalid option -- 'h'"),
            (vec!["-V"], "invalid option -- 'V'"),
            (vec!["-x"], "invalid option -- 'x'"),
            (
                vec!["--definitely-invalid"],
                "unrecognized option '--definitely-invalid'",
            ),
        ] {
            let e = r(&args);
            assert_eq!(e.code, 1, "{args:?}");
            assert!(e.stdout.is_empty(), "{args:?}");
            let first = String::from_utf8_lossy(&e.stderr)
                .lines()
                .next()
                .unwrap_or_default()
                .to_string();
            assert_eq!(first, format!("tr: {want}"), "{args:?}");
            assert!(
                String::from_utf8_lossy(&e.stderr)
                    .contains("Try 'tr --help' for more information."),
                "{args:?}"
            );
        }
        // every long-option prefix is unique in GNU's table (`complement`, `delete`,
        // `squeeze-repeats`, `truncate-set1`, `help`, `version`), so an abbreviation is
        // never ambiguous here — it is the option
        for (args, flag) in [
            (vec!["--c", "a", "b"], "complement"),
            (vec!["--d", "a"], "delete"),
            (vec!["--s", "a"], "squeeze"),
            (vec!["--t", "a", "b"], "truncate_set1"),
        ] {
            let a = p(&args);
            match flag {
                "complement" => assert!(a.complement, "{args:?}"),
                "delete" => assert!(a.delete, "{args:?}"),
                "squeeze" => assert!(a.squeeze, "{args:?}"),
                _ => assert!(a.truncate_set1, "{args:?}"),
            }
        }
    }

    #[test]
    fn help_and_version_beat_the_checks_that_follow_them() {
        for args in [
            vec!["--help"],
            vec!["--help", "--definitely-invalid"],
            vec!["--version", "-q"],
            vec!["--he"],
            vec!["--vers"],
        ] {
            let out = r(&args);
            assert_eq!(
                out.code,
                0,
                "{args:?} {:?}",
                String::from_utf8_lossy(&out.stderr)
            );
            assert!(!out.stdout.is_empty(), "{args:?}");
            assert!(out.stderr.is_empty(), "{args:?}");
        }
        // … while an error before one of them is still an error
        let e = r(&["--definitely-invalid", "--help"]);
        assert_eq!(e.code, 1);
        assert!(
            String::from_utf8_lossy(&e.stderr)
                .contains("unrecognized option '--definitely-invalid'"),
            "{:?}",
            String::from_utf8_lossy(&e.stderr)
        );
        // and a set spelled like one of them, after `--`, is a set
        assert_eq!(raw_sets(&["--", "--help"]), vec!["--help"]);
        assert_eq!(raw_sets(&["--", "--version", "x"]), vec!["--version", "x"]);
    }

    #[test]
    fn help_lists_every_in_scope_option() {
        let text = help_text();
        assert!(text.contains("tr [OPTION]... SET1 [SET2]"), "{text}");
        for o in [
            "-c",
            "-C",
            "--complement",
            "-d, --delete",
            "-s, --squeeze-repeats",
            "-t, --truncate-set1",
            "--help",
            "--version",
            "use the complement of SET1",
            "delete characters in SET1, do not translate",
            "first truncate SET1 to length of SET2",
        ] {
            assert!(text.contains(o), "{o} missing from --help:\n{text}");
        }
        // clap renders a `visible_short_alias` as `[alias: -C]`; GNU's row reads
        // `-c, -C, --complement`. Both list the three names (G11); the wording may differ
        // from GNU's (08 §2), the set of options may not.
        assert!(
            version_text().starts_with("tr (gvnix, GNU coreutils compatible) 9.4\n"),
            "{}",
            version_text()
        );
    }
}
