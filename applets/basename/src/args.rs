use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2). `command()` starts from upstream `uu_app()`
// (`src/uu/basename/src/basename.rs`), with the long options in GNU `basename.c`
// `long_options` order so the core's ambiguity messages list them as glibc does:
//   -a, --multiple       support multiple arguments and treat each as a NAME
//   -s, --suffix=SUFFIX  remove any trailing SUFFIX; implies -a
//   -z, --zero           end each output line with NUL, not newline
//       --help           display this help and exit
//       --version        output version information and exit
//   NAME [SUFFIX]        operands (the single-name form)
// Out of scope: none (spec card §3) — every GNU option for this command is above.
//
// GNU's optstring is `+a s: z`: the leading `+` stops option parsing at the first operand,
// so `basename a -s .h b.h` treats `-s`, `.h` and `b.h` as operands. clap has no `+`, but
// `trailing_var_arg(true)` on the command and on the NAME operand gives the same split
// (that is what upstream does) — and since api-0.4 it is also what the core's option table
// reads: such a command is checked the way `+` does (04 §2, `is_require_order`), options up
// to the first operand and nothing after it. So every glibc option message, the
// missing-value pair included, comes from the core, and `parse()` only sees arguments it is
// left to judge (`allow_hyphen_values` on `-s` is glibc taking the next argv as a value).

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BasenameArgs {
    /// The NAME operands to process. In the single-name form the `[SUFFIX]` operand has
    /// already been taken out of this list (as upstream's `uumain` does).
    pub names: Vec<OsString>,
    /// The SUFFIX to remove; empty = none (`-s ''` and the single-name form both give `""`,
    /// which strips nothing, as in GNU).
    pub suffix: OsString,
    /// `-z`: end each output line with NUL, not newline.
    pub zero: bool,
    /// Whether more than one NAME is accepted: `-a`, or `-s` (which implies it, spec card §2).
    pub multiple: bool,
    /// Set instead when `--help` or `--version` was given as an option: GNU prints it and
    /// exits 0 without looking at the operands.
    pub display: Option<Display>,
}

/// What a `--help`/`--version` option asks for (glibc handles both while it parses options,
/// so they win over any operand error and over an option that follows them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

mod options {
    pub const MULTIPLE: &str = "multiple";
    pub const NAME: &str = "name";
    pub const SUFFIX: &str = "suffix";
    pub const ZERO: &str = "zero";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

// upstream: src/uu/basename/src/basename.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`uu_app`), adapted: GNU's `long_options` order, GNU's English help text instead of
// uucore's localization, and no `-h`/`-V` — GNU coreutils 9.4 has no short form of
// `--help`/`--version` for `basename` (`basename -h x` is `invalid option -- 'h'`, proven
// with `cargo xtask gnu-run basename -- -h x`), which clap's automatic flags would accept.
pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("basename")
        .about("Strip directory and suffix from file names.\n\nPrint NAME with any leading directory components removed.\nIf specified, also remove a trailing SUFFIX.")
        .override_usage("basename NAME [SUFFIX]\n  or:  basename OPTION... NAME...")
        .infer_long_args(true)
        // GNU has no short form of `--help`/`--version` for basename, so no auto `-h`/`-V`:
        // `basename -h x` and `basename -V` are `invalid option` errors there (checked with
        // `cargo xtask gnu-run`), which clap's automatic flags would accept. The two long
        // options are declared below as ordinary flags; the text they print is ours
        // (`help_text`, `version_text`), rendered by `help_command()`.
        .disable_help_flag(true)
        .disable_version_flag(true)
        .arg(
            Arg::new(MULTIPLE)
                .short('a')
                .long(MULTIPLE)
                .help("support multiple arguments and treat each as a NAME")
                .action(ArgAction::SetTrue)
                .overrides_with(MULTIPLE),
        )
        .arg(
            Arg::new(SUFFIX)
                .short('s')
                .long(SUFFIX)
                .value_name("SUFFIX")
                .value_parser(value_parser!(OsString))
                // glibc takes the next argv as an option's value unconditionally, so
                // `basename -s -a x/y` has the suffix `-a`. Without this clap would refuse
                // the `-a` (and report its own error instead of running the applet).
                .allow_hyphen_values(true)
                // A plain `ArgAction::Set`, as 04 §2 asks: `basename -s` with nothing after
                // it is stopped by the core's `+` check in glibc's words, so clap never sees
                // that shape and needs no tolerance of its own here.
                .help("remove any trailing SUFFIX; implies -a")
                .overrides_with(SUFFIX),
        )
        .arg(
            Arg::new(ZERO)
                .short('z')
                .long(ZERO)
                .help("end each output line with NUL, not newline")
                .action(ArgAction::SetTrue)
                .overrides_with(ZERO),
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
        .arg(
            Arg::new(NAME)
                .action(ArgAction::Append)
                .value_parser(value_parser!(OsString))
                .hide(true)
                .trailing_var_arg(true),
        )
        // The same rule, set where the core looks at it: a *command*-level
        // `trailing_var_arg` whose last positional takes no hyphen values is GNU's `+`
        // optstring to the core's option table (`OptTable::is_require_order`,
        // crates/gvnix-applet-api/src/getopt.rs): options are checked up to the first
        // operand, so `basename -s` gets glibc's message while `basename a -q` has the
        // operand `-q`, not an invalid option (04 §2).
        .trailing_var_arg(true)
        .after_help(
            "Examples:\n  \
             basename /usr/bin/sort          -> \"sort\"\n  \
             basename include/stdio.h .h     -> \"stdio\"\n  \
             basename -s .h include/stdio.h  -> \"stdio\"\n  \
             basename -a any/str1 any/str2   -> \"str1\" followed by \"str2\"",
        )
}

/// The option definitions as `--help` should show them: every option with the value it
/// takes (`-s, --suffix=<SUFFIX>`, as GNU's help row reads it), which `command()` cannot
/// render: `basename --suffix .h` has to work without `=`, so clap renders the value the
/// way it parses it. Same ids, same order, same help text; never used for parsing.
fn help_command() -> clap::Command {
    use options::*;
    clap::Command::new("basename")
        .about("Strip directory and suffix from file names.\n\nPrint NAME with any leading directory components removed.\nIf specified, also remove a trailing SUFFIX.")
        .override_usage("basename NAME [SUFFIX]\n  or:  basename OPTION... NAME...")
        .infer_long_args(true)
        .disable_help_flag(true)
        .disable_version_flag(true)
        .arg(
            Arg::new(MULTIPLE)
                .short('a')
                .long(MULTIPLE)
                .help("support multiple arguments and treat each as a NAME")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(SUFFIX)
                .short('s')
                .long(SUFFIX)
                .value_name("SUFFIX")
                .require_equals(true)
                .help("remove any trailing SUFFIX; implies -a"),
        )
        .arg(
            Arg::new(ZERO)
                .short('z')
                .long(ZERO)
                .help("end each output line with NUL, not newline")
                .action(ArgAction::SetTrue),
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
        .after_help(
            "Examples:\n  \
             basename /usr/bin/sort          -> \"sort\"\n  \
             basename include/stdio.h .h     -> \"stdio\"\n  \
             basename -s .h include/stdio.h  -> \"stdio\"\n  \
             basename -a any/str1 any/str2   -> \"str1\" followed by \"str2\"",
        )
}

/// The text of `basename --help` (stdout, exit 0). G11 asks for every in-scope option to
/// be listed, not for GNU's bytes; the wording follows GNU's option rows.
pub fn help_text() -> String {
    help_command().render_help().to_string()
}

/// The text of `basename --version` (stdout, exit 0). GNU prints its package and copyright;
/// gvnix names itself, as the `echo` applet does.
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Basename as gvnix_applet_api::AppletImpl>::META)
}

// upstream: src/uu/basename/src/basename.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`uumain`: the operand/suffix split and the two operand errors), adapted: the result goes
// in `BasenameArgs`, the output is written in `run.rs`, and the two `UUsageError`s become
// `UsageError`s whose text is GNU's exactly (`quote` = GNU's `quote()` in a UTF-8 locale).
pub fn parse(m: &ArgMatches, _ctx: &ParseCtx) -> Result<BasenameArgs, UsageError> {
    use options::*;
    // glibc handles `--help`/`--version` while it reads the options, before it looks at the
    // operands: `basename --help -s` prints the help and exits 0. Since api-0.4 the core
    // ends option processing there as well, so clap only sees the arguments up to the help
    // option — `basename --help --definitely-invalid` prints the help instead of being an
    // error, exactly as GNU does (04 §2). (An operand that merely looks like one of them is
    // not an option — GNU's `+`, which `command()` mirrors — so `basename x --help` prints
    // `x` and `basename --suffix --help a.h` has the suffix `--help`.)
    let display = if m.get_flag(HELP) {
        Some(Display::Help)
    } else if m.get_flag(VERSION) {
        Some(Display::Version)
    } else {
        None
    };
    if let Some(d) = display {
        return Ok(BasenameArgs {
            names: Vec::new(),
            suffix: OsString::new(),
            zero: false,
            multiple: false,
            display: Some(d),
        });
    }
    // Every option error — `option requires an argument -- 's'` and
    // `option '--suffix' requires an argument` included, because `command()` is a `+`
    // (require-order) command and the core checks it that way (04 §2, api-0.4) — has been
    // reported before `parse()` runs. What is left here is GNU's operand checking.
    let mut names: Vec<OsString> = m
        .get_many::<OsString>(NAME)
        .map(|v| v.cloned().collect())
        .unwrap_or_default();
    let zero = m.get_flag(ZERO);
    // `-s` implies `-a` (spec card §2, as in GNU: `case 's': suffix = optarg; multiple = true;`).
    let multiple = m.get_flag(MULTIPLE) || m.get_one::<OsString>(SUFFIX).is_some();
    // GNU checks the operands in this order, after the options:
    //   if (argc <= optind)                error (0, 0, "missing operand")
    //   if (optind + 2 < argc && !multiple) error (0, 0, "extra operand %s", quote (argv[optind + 2]))
    if names.is_empty() {
        return Err(UsageError::new("missing operand"));
    }
    let suffix = if multiple {
        m.get_one::<OsString>(SUFFIX).cloned().unwrap_or_default()
    } else {
        if names.len() > 2 {
            return Err(UsageError::new(format!(
                "extra operand {}",
                quote_name(&names[2], QuoteStyle::Locale)
            )));
        }
        // The single-name form: `[SUFFIX]` is the second operand, and it is not a name.
        if names.len() == 2 {
            names.remove(1)
        } else {
            OsString::new()
        }
    };
    Ok(BasenameArgs {
        names,
        suffix,
        zero,
        multiple,
        display: None,
    })
}

/// What the core hands `parse()`: the arguments of this invocation, up to the last one its
/// check looked at (04 §8; api-0.4 also ends them at a `--help`/`--version`). `parse()`
/// does not read them: every option in what it is given is already validated. The tests
/// build a `ParseCtx` the way the core does.
#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "basename".into(),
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
        .try_get_matches_from(std::iter::once("basename").chain(args.iter().copied()))
        .unwrap_or_else(|e| panic!("clap must accept {args:?}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> BasenameArgs {
        parse(&matches_for(args), &ctx_for(args)).expect("parse")
    }

    /// The usage error `parse()` produces for these arguments.
    fn err(args: &[&str]) -> UsageError {
        parse(&matches_for(args), &ctx_for(args)).expect_err("usage error")
    }

    /// A whole in-process invocation: the core's option check, then clap, then `parse()` and
    /// `run()` (04 §2). `matches_for` skips the core's check, so every usage error the core
    /// reports is asserted through here — with the text GNU prints for the same arguments.
    fn r(args: &[&str]) -> gvnix_applet_api::testing::RunOutput {
        gvnix_applet_api::testing::run::<crate::Basename>(args, b"")
    }

    /// What GNU prints for these argument vectors (`cargo xtask gnu-run basename -- …`).
    #[test]
    fn single_name_form() {
        let a = p(&["/usr/bin/sort"]);
        assert_eq!(a.names, vec![os("/usr/bin/sort")]);
        assert_eq!(a.suffix, os(""));
        assert!(!a.multiple && !a.zero);
        let a = p(&["include/stdio.h", ".h"]);
        assert_eq!(a.names, vec![os("include/stdio.h")]);
        assert_eq!(a.suffix, os(".h"));
        // an option-looking second operand is a SUFFIX, not an option (GNU's `+`)
        let a = p(&["a-a", "-a"]);
        assert_eq!(a.names, vec![os("a-a")]);
        assert_eq!(a.suffix, os("-a"));
        let a = p(&["a--help", "--help"]);
        assert_eq!(a.suffix, os("--help"));
        // `-s` is not required for the empty suffix
        assert_eq!(p(&["a.b"]).suffix, os(""));
        assert_eq!(p(&["a.b", ""]).suffix, os(""));
    }

    #[test]
    fn a() {
        for f in ["-a", "--multiple", "--mul", "--m"] {
            let a = p(&[f, "a/b", "c/d"]);
            assert!(a.multiple, "{f}");
            assert_eq!(a.names, vec![os("a/b"), os("c/d")]);
            assert_eq!(a.suffix, os(""));
        }
        // `-a` with three or more names is fine
        assert_eq!(
            p(&["-a", "1/foo", "q/bar", "x/y/baz"]).names.len(),
            3,
            "-a takes any number of names"
        );
    }

    #[test]
    fn s_implies_a() {
        for f in ["-s", "--suffix", "--suf", "--su", "--s"] {
            let a = p(&[f, ".exe", "/foo/bar/baz.exe"]);
            assert!(a.multiple, "{f}");
            assert_eq!(a.suffix, os(".exe"));
            assert_eq!(a.names, vec![os("/foo/bar/baz.exe")]);
        }
        // `-s=X`, `-sX`, and a repeated `-s` (the last one wins, as in GNU)
        assert_eq!(p(&["--suffix=.h", "a.h"]).suffix, os(".h"));
        assert_eq!(p(&["-s.h", "a.h"]).suffix, os(".h"));
        assert_eq!(p(&["-s", ".h", "-s", ".c", "foo.c"]).suffix, os(".c"));
        assert_eq!(
            p(&["--suffix", ".h", "--suffix", ".c", "a.c"]).suffix,
            os(".c")
        );
        // `-as VALUE` in one cluster
        let a = p(&["-as", ".h", "foo.c", "bar.c", "bar.h"]);
        assert!(a.multiple);
        assert_eq!(a.suffix, os(".h"));
        assert_eq!(a.names, vec![os("foo.c"), os("bar.c"), os("bar.h")]);
    }

    #[test]
    fn z() {
        for f in ["-z", "--zero", "--ze"] {
            assert!(p(&[f, "/foo/bar"]).zero, "{f}");
        }
        // a repeated `-z` changes nothing, and `-z` does not imply `-a`
        assert!(p(&["-zz", "-z", "foo/bar"]).zero);
        assert!(!p(&["-z", "foo.c", "c"]).multiple);
        assert_eq!(p(&["-z", "foo.c", "c"]).suffix, os("c"));
        // `-zs VALUE` and `-sz VALUE`: in a cluster, `s` takes the rest of the cluster as
        // its value, so `-sz .h x.h` has the suffix `z` — exactly what glibc does.
        let a = p(&["-zs", ".h", "x.h", "y.h"]);
        assert!(a.zero && a.multiple && a.suffix == os(".h"));
        assert_eq!(a.names, vec![os("x.h"), os("y.h")]);
        let b = p(&["-sz", ".h", "x.h"]);
        assert!(!b.zero && b.multiple && b.suffix == os("z"));
        assert_eq!(b.names, vec![os(".h"), os("x.h")]);
        // `-s` takes the next argv as its value even when it looks like an option (glibc)
        let c = p(&["-s", "-a", "x/y"]);
        assert_eq!(c.suffix, os("-a"));
        assert_eq!(c.names, vec![os("x/y")]);
        let d = p(&["-a", "-s", "-z", "x/h"]);
        assert_eq!(d.suffix, os("-z"));
        assert!(!d.zero, "`-z` was the suffix, not the flag");
    }

    #[test]
    fn operands_are_everything_after_the_first_one() {
        // GNU's `+a s: z`: the first operand ends option parsing, so these tokens are names.
        let a = p(&["a", "-s"]);
        assert!(!a.multiple);
        assert_eq!(a.names, vec![os("a")]);
        assert_eq!(a.suffix, os("-s"));
        let a = p(&["x", "-q"]);
        assert_eq!(
            a.suffix,
            os("-q"),
            "an unknown option after an operand is a suffix"
        );
        let a = p(&["/a/b", "--zero"]);
        assert!(!a.zero);
        assert_eq!(a.suffix, os("--zero"));
        let a = p(&["-a", "x", "-s"]);
        assert_eq!(a.names, vec![os("x"), os("-s")]);
        // before any operand, `--` ends option parsing and is not an operand itself
        let a = p(&["--", "-a"]);
        assert_eq!(a.names, vec![os("-a")]);
        let a = p(&["-a", "--", "-x"]);
        assert_eq!(a.names, vec![os("-x")]);
        let a = p(&["-s", ".h", "--", "a.h"]);
        assert_eq!(a.names, vec![os("a.h")]);
        assert_eq!(a.suffix, os(".h"));
        // after an operand, `--` is an operand like any other (GNU prints it)
        let a = p(&["-a", "x", "--", "-y"]);
        assert_eq!(a.names, vec![os("x"), os("--"), os("-y")]);
        let a = p(&["-a", "x", "--"]);
        assert_eq!(a.names, vec![os("x"), os("--")]);
        // `-` alone is an operand, not stdin
        assert_eq!(p(&["-"]).names, vec![os("-")]);
    }

    #[test]
    fn missing_and_extra_operands_are_usage_errors() {
        for args in [
            &[][..],
            &["-a"][..],
            &["-z"][..],
            &["-s", ".h"][..],
            &["-s", ".h", "--"][..],
        ] {
            assert_eq!(err(args).message, "missing operand", "{args:?}");
        }
        // GNU names the *third* operand, quoted with GNU's `quote()` (‘x’ in a UTF-8 locale)
        assert_eq!(
            err(&["a", "b", "c"]).message,
            "extra operand \u{2018}c\u{2019}"
        );
        assert_eq!(
            err(&["a", "-s", ".h", "b.h"]).message,
            "extra operand \u{2018}.h\u{2019}"
        );
        assert_eq!(
            err(&["a b", "x", "c d"]).message,
            "extra operand \u{2018}c d\u{2019}"
        );
        // a `'` in the name is not escaped (GNU 9.4 in the reference container)
        assert_eq!(
            err(&["a'b", "x", "c'd"]).message,
            "extra operand \u{2018}c'd\u{2019}"
        );
        // `--` before any operand is not an operand: `a`, `--`, `b` are three names here
        assert_eq!(
            err(&["--", "a", "--", "b"]).message,
            "extra operand \u{2018}b\u{2019}"
        );
        // three names with `-a` are not an error
        assert_eq!(p(&["-a", "a", "b", "c"]).names.len(), 3);
    }

    /// What a real invocation prints: the core's GNU text, its "Try …" line, exit 1, no
    /// stdout. Unlike `matches_for`, `testing::run` runs the core's option check first, so
    /// it reaches the errors the core itself reports (04 §2).
    fn assert_usage(args: &[&str], message: &str) {
        let out = r(args);
        assert_eq!(out.code, 1, "{args:?} stdout: {:?}", out.stdout);
        assert!(out.stdout.is_empty(), "{args:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            format!("basename: {message}\nTry 'basename --help' for more information.\n"),
            "{args:?}"
        );
    }

    #[test]
    fn a_suffix_option_without_a_value_is_gnus_error() {
        // api-0.4: `command()` is a `+` (require-order) command, so the core's own option
        // check reports these in glibc's words (04 §2) — clap and `parse()` never see them,
        // which is why they go through the in-process harness, not through `matches_for`.
        // Every wording below was checked with `cargo xtask gnu-run basename -- …`.
        for (args, want) in [
            (&["-s"][..], "option requires an argument -- 's'"),
            (&["--suffix"][..], "option '--suffix' requires an argument"),
            (&["--su"][..], "option '--suffix' requires an argument"),
            (&["--s"][..], "option '--suffix' requires an argument"),
            (&["-as"][..], "option requires an argument -- 's'"),
            (&["-zs"][..], "option requires an argument -- 's'"),
            (&["-a", "-s"][..], "option requires an argument -- 's'"),
            (
                &["-s", ".h", "--suffix"][..],
                "option '--suffix' requires an argument",
            ),
            (&["-s", "-a"][..], "missing operand"), // `-a` is the value; no name is left
        ] {
            assert_usage(args, want);
        }
        // not errors: the value is there (even when it looks like an option), or the token
        // is an operand because GNU's `+` stopped option parsing
        for args in [
            &["-s", ".h", "a.h"][..],
            &["-s", "-a", "x/y"][..],
            &["-sa", ".h", "x.h"][..], // the suffix is "a": the rest of the cluster
            &["-s.h", "a.h"][..],
            &["--suffix=.h", "a.h"][..],
            &["a", "-s"][..],
            &["-a", "x", "--", "-s"][..],
        ] {
            let a = p(args);
            assert!(!a.names.is_empty(), "{args:?} is not a missing-value error");
            assert_eq!(a.display, None, "{args:?}");
        }
        // an empty value is a real value: `-s '' a.b` removes nothing, as GNU does
        assert_eq!(p(&["-s", "", "a.b"]).suffix, os(""));
    }

    #[test]
    fn unknown_options_are_rejected_with_glibc_words_by_the_core() {
        // The core's option check produces these (04 §2); `parse()` never sees them, so the
        // test goes through the in-process harness. All are exit 1 in GNU, as checked with
        // `cargo xtask gnu-run basename -- …`.
        assert_usage(&["-q", "/x"], "invalid option -- 'q'");
        assert_usage(
            &["--definitely-invalid"],
            "unrecognized option '--definitely-invalid'",
        );
        assert_usage(&["--zz"], "unrecognized option '--zz'");
        // `-h` and `-V` are NOT options of GNU basename (spec card §7 pitfall check): our
        // command declares the long forms only. `matches_for` alone would not prove that —
        // it is `command()` itself that has no short form, and the core that words it.
        assert_usage(&["-h", "/x"], "invalid option -- 'h'");
        assert_usage(&["-V"], "invalid option -- 'V'");
    }

    #[test]
    fn help_and_version_are_recognized_like_glibc() {
        // glibc accepts any unambiguous prefix of a long option. The *text* the two print is
        // gvnix's (G11 checks that it lists every in-scope option), which is why they are
        // not in the G5 matrix; their recognition is pinned here.
        for f in ["--help", "--he", "--h", "--version", "--ver", "--v"] {
            let want = if f.starts_with("--h") {
                Display::Help
            } else {
                Display::Version
            };
            assert_eq!(p(&[f]).display, Some(want), "{f}");
        }
        // glibc handles them inside the option loop, so they win over every operand error
        // and over any option that follows them — and since api-0.4 the core ends option
        // processing at the first one, so clap only sees the arguments up to it (04 §2).
        // Through the whole invocation, because `matches_for` has no such cut: clap alone
        // refuses the `-s` in `["--help", "-s"]`, which GNU never looks at.
        for args in [
            &["--help"][..],
            &["--help", "-s"][..], // `-s` without a value is never reached
            &["--help", "x"][..],  // … nor is any operand
            &["--help", "--definitely-invalid"][..],
            &["--version", "-s"][..],
            &["-a", "--version"][..],
        ] {
            let out = r(args);
            assert_eq!(
                out.code,
                0,
                "{args:?} stderr: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            assert!(out.stderr.is_empty(), "{args:?}");
            assert!(!out.stdout.is_empty(), "{args:?} printed nothing");
        }
        // at the parse level, for the vectors clap accepts by itself: the flag is what is
        // read, never an operand that follows it
        for args in [
            &["--help"][..],
            &["--help", "x"][..],
            &["-a", "--version"][..],
        ] {
            assert!(p(args).display.is_some(), "{args:?}");
        }
        // … but after the first operand they are names, not options (GNU's `+`), and as the
        // value of `-s` they are a suffix
        assert_eq!(p(&["x", "--help"]).display, None);
        assert_eq!(p(&["x", "--help"]).suffix, os("--help"));
        assert_eq!(p(&["--suffix", "--help", "a.h"]).display, None);
        assert_eq!(p(&["--suffix", "--help", "a.h"]).suffix, os("--help"));
        // `--m` is `--multiple`, not a request; a lone `--` ends option parsing
        let a = p(&["--m", "a/b"]);
        assert_eq!(a.display, None);
        assert!(a.multiple);
    }

    #[test]
    fn help_lists_every_in_scope_option() {
        let h = help_text();
        for o in [
            "-a",
            "--multiple",
            "-s",
            "--suffix=<SUFFIX>",
            "-z",
            "--zero",
            "--help",
            "--version",
        ] {
            assert!(h.contains(o), "{o} missing from --help:\n{h}");
        }
        assert!(h.contains("Usage: basename NAME [SUFFIX]"), "{h}");
        assert!(
            h.contains("remove any trailing SUFFIX; implies -a"),
            "GNU's row for -s:\n{h}"
        );
        assert!(version_text().starts_with("basename (gvnix, GNU coreutils compatible) 9.4\n"));
    }

    fn os(s: &str) -> OsString {
        OsString::from(s)
    }
}
