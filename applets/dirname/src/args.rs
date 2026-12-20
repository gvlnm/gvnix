use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2). `command()` starts from upstream `uu_app()`
// (`src/uu/dirname/src/dirname.rs`), with the long options in GNU `dirname.c`
// `long_options` order so the core's ambiguity messages list them as glibc does:
//   -z, --zero     end each output line with NUL, not newline
//       --help     display this help and exit
//       --version  output version information and exit
//   NAME…          operands
// Out of scope: none (spec card §3) — every GNU option for this command is above.
//
// GNU's optstring for `dirname` is plain `z`, **not** `+z` (unlike `basename`): options are
// recognised anywhere, so `dirname a -z` prints `.` NUL-terminated, and an option-looking
// operand is an option (`dirname x -q` is `invalid option -- 'q'`). Proven with
// `cargo xtask gnu-run dirname -- a -z` / `-- x -q`; see NOTES.md, which also notes that
// docs/04 §2 lists `dirname` as a `+` example. So no `trailing_var_arg` here.
//
// GNU has no short form of `--help`/`--version` for `dirname` (`dirname -h` is
// `invalid option -- 'h'`), so clap's automatic `-h`/`-V` flags are disabled and the two
// long options are declared as ordinary flags. 04 §2: the core reads flags with the id
// `help`/`version` to end option processing there, exactly as glibc does.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirnameArgs {
    /// The NAME operands to process, in order.
    pub names: Vec<OsString>,
    /// `-z`: end each output line with NUL instead of a newline.
    pub zero: bool,
    /// Set instead when `--help` or `--version` was given as an option: GNU prints it and
    /// exits 0 without looking at the operands.
    pub display: Option<Display>,
}

/// What a `--help`/`--version` option asks for (glibc handles both inside the option loop,
/// so they win over the missing-operand error and over anything that follows them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

// upstream: src/uu/dirname/src/dirname.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`mod options`) — the same ids, so `command()`/`parse()` read as upstream's. `HELP` and
// `VERSION` are ours: upstream gets them from clap.
mod options {
    pub const ZERO: &str = "zero";
    pub const DIR: &str = "dir";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

// upstream: src/uu/dirname/src/dirname.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`uu_app`), adapted: GNU `dirname.c` `long_options` order, GNU's English help text instead
// of uucore's localization, and no `-h`/`-V` (see the note at the top of this file). Kept
// from upstream: `infer_long_args(true)`, `args_override_self(true)`, the hidden `dir`
// positional with `ValueHint::AnyPath`, and `--help`/`--version` as the only other options.
pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("dirname")
        .about("Output each NAME with its last non-slash component and trailing slashes removed.\n\nOutput each NAME with its last non-slash component and trailing slashes\nremoved; if NAME contains no /'s, output '.' (meaning the current directory).")
        .override_usage("dirname [OPTION] NAME...")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .args_override_self(true)
        .infer_long_args(true)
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
            Arg::new(DIR)
                .hide(true)
                .action(ArgAction::Append)
                .value_hint(clap::ValueHint::AnyPath)
                .value_parser(value_parser!(OsString)),
        )
        .after_help(
            "Examples:\n  \
             dirname /usr/bin/           -> \"/usr\"\n  \
             dirname dir1/str dir2/str   -> \"dir1\" followed by \"dir2\"\n  \
             dirname stdio.h                   -> \".\"",
        )
}

/// The text of `dirname --help` (stdout, exit 0). G11 asks for every in-scope option to be
/// listed, not for GNU's bytes; the wording follows GNU's option rows. `command()` renders
/// it directly — unlike `basename`, `dirname` has no option that takes a value, so there is
/// no clap rendering difference to work around.
pub fn help_text() -> String {
    command().render_help().to_string()
}

/// The text of `dirname --version` (stdout, exit 0). GNU prints its package and copyright;
/// gvnix names itself, as the `echo` and `basename` applets do.
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Dirname as gvnix_applet_api::AppletImpl>::META)
}

// upstream: src/uu/dirname/src/dirname.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`uumain`: the line-ending flag and the `ok_or_else(|| UUsageError::new(1, "missing
// operand"))` on the operands), adapted: the result goes in `DirnameArgs`, the output is
// written in `run.rs`, and the `UUsageError` becomes a `UsageError` whose text is GNU's
// exactly (the core adds the program name, the "Try …" line, and GNU's exit code 1).
pub fn parse(m: &ArgMatches, _: &ParseCtx) -> Result<DirnameArgs, UsageError> {
    use options::*;
    // glibc prints `--help`/`--version` from inside the option loop and exits, before it
    // looks at the operands: `dirname --help` alone is not a missing-operand error, and
    // since api-0.4 the core ends option processing there too, so clap only sees the
    // arguments up to that option (`dirname --help --definitely-invalid` prints the help,
    // while `dirname --definitely-invalid --help` is an error, as in glibc's order).
    let display = if m.get_flag(HELP) {
        Some(Display::Help)
    } else if m.get_flag(VERSION) {
        Some(Display::Version)
    } else {
        None
    };
    if let Some(d) = display {
        return Ok(DirnameArgs {
            names: Vec::new(),
            zero: false,
            display: Some(d),
        });
    }
    // Every option error (`invalid option -- 'q'`, `unrecognized option '--foo'`,
    // `option '--zero' doesn't allow an argument`, …) was reported by the core before clap
    // ran (04 §2). What is left here is GNU's one operand check:
    //   if (optind == argc) error (0, 0, "missing operand");
    let names: Vec<OsString> = m
        .get_many::<OsString>(DIR)
        .map(|v| v.cloned().collect())
        .unwrap_or_default();
    if names.is_empty() {
        return Err(UsageError::new("missing operand"));
    }
    Ok(DirnameArgs {
        names,
        zero: m.get_flag(ZERO),
        display: None,
    })
}

/// What the core hands `parse()`: the arguments of this invocation (04 §8; api-0.4 also
/// ends them at a `--help`/`--version`). `parse()` does not read them: every option in what
/// it is given is already validated. The tests build a `ParseCtx` the way the core does.
#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "dirname".into(),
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
        .try_get_matches_from(std::iter::once("dirname").chain(args.iter().copied()))
        .unwrap_or_else(|e| panic!("clap must accept {args:?}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> DirnameArgs {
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
        gvnix_applet_api::testing::run::<crate::Dirname>(args, b"")
    }

    fn names(args: &[&str]) -> Vec<String> {
        p(args)
            .names
            .iter()
            .map(|n| n.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn operands_are_kept_in_order() {
        assert_eq!(names(&["a/b"]), ["a/b"]);
        assert_eq!(names(&["/usr/bin/", "stdio.h"]), ["/usr/bin/", "stdio.h"]);
        assert_eq!(names(&["a", "b", "c", "d"]), ["a", "b", "c", "d"]);
        // an empty operand and a `-` operand are names like any other (GNU: `.` for both);
        // the first `--` is glibc's end-of-options marker, the rest are names
        assert_eq!(names(&["", "-", "--", "--"]), ["", "-", "--"]);
        assert_eq!(names(&["./"]), ["./"]);
        assert!(!p(&["x"]).zero);
        assert_eq!(p(&["x"]).display, None);
    }

    /// G3 item 1: `-z` / `--zero`, in a cluster, repeated, and abbreviated.
    #[test]
    fn zero_in_every_form_gnu_allows() {
        for f in ["-z", "--zero", "--zer", "--ze", "--z"] {
            assert!(p(&[f, "a/b"]).zero, "{f}");
        }
        // a cluster of one letter repeated, and the flag before/after/around the operands:
        // GNU's optstring is `z`, not `+z`, so options are parsed everywhere
        assert!(p(&["-z", "-z", "a/b"]).zero);
        assert!(p(&["-zz", "a/b"]).zero);
        assert!(p(&["a/b", "-z"]).zero, "an option after an operand");
        assert!(p(&["-z", "a/b", "--zero", "c/d"]).zero);
        assert_eq!(names(&["a/b", "-z", "c/d"]), ["a/b", "c/d"]);
        // the flag's position does not reorder the operands
        assert_eq!(names(&["b", "-z", "a"]), ["b", "a"]);
    }

    #[test]
    fn double_dash_ends_option_processing() {
        // after `--` everything is a name, even something that spells an option
        assert_eq!(names(&["--", "-z"]), ["-z"]);
        assert!(!p(&["--", "-z", "a"]).zero, "`-z` after `--` is data");
        assert_eq!(names(&["--", "--help"]), ["--help"]);
        assert_eq!(names(&["-z", "--", "-x"]), ["-x"]);
        assert!(
            p(&["-z", "--", "-x"]).zero,
            "a flag before `--` still counts"
        );
        // `--` itself is not an operand, and no operand at all is GNU's missing operand
        assert_eq!(names(&["a", "--", "--"]), ["a", "--"]);
        assert_eq!(err(&["--"]).message, "missing operand");
    }

    #[test]
    fn help_and_version_flags_are_reported_to_parse() {
        for f in ["--help", "--he", "--h"] {
            assert_eq!(p(&[f]).display, Some(Display::Help), "{f}");
            assert_eq!(p(&[f, "a/b"]).display, Some(Display::Help), "{f}");
        }
        for f in ["--version", "--ver", "--v"] {
            assert_eq!(p(&[f]).display, Some(Display::Version), "{f}");
        }
        // whichever comes first wins, as in glibc's option loop (the core stops option
        // processing there, so clap never sees the second one)
        assert_eq!(p(&["--help"]).display, Some(Display::Help));
        // a name that merely spells one of them is a name: `-h`/`-V` are not options, and
        // after `--` there are only names
        assert_eq!(p(&["--", "--help"]).display, None);
        assert_eq!(names(&["--", "--version"]), ["--version"]);
    }

    #[test]
    fn missing_operand_is_a_usage_error() {
        for a in [
            &[][..],
            &["-z"][..],
            &["--zero"][..],
            &["--"][..],
            &["-zz"][..],
        ] {
            assert_eq!(err(a).message, "missing operand", "{a:?}");
        }
    }

    /// The usage errors the *core* prints, at run level: GNU's words, GNU's exit code (1 for
    /// `dirname`, which is `USAGE_EXIT`).
    #[test]
    fn option_errors_are_gnu_words_at_run_level() {
        for (args, want) in [
            (vec!["-q"], "invalid option -- 'q'"),
            // an option after an operand is still an option (GNU's optstring has no `+`)
            (vec!["x", "-q"], "invalid option -- 'q'"),
            (vec!["-h"], "invalid option -- 'h'"),
            (vec!["-V"], "invalid option -- 'V'"),
            (
                vec!["--definitely-invalid"],
                "unrecognized option '--definitely-invalid'",
            ),
            (vec!["--zero="], "option '--zero' doesn't allow an argument"),
            (
                vec!["--zero=x"],
                "option '--zero' doesn't allow an argument",
            ),
            (vec!["-z=1"], "invalid option -- '='"),
        ] {
            let e = r(&args);
            assert_eq!(e.code, 1, "{args:?}");
            assert!(e.stdout.is_empty(), "{args:?}");
            let want = format!("dirname: {want}\nTry 'dirname --help' for more information.\n",);
            assert_eq!(String::from_utf8_lossy(&e.stderr), want, "{args:?}");
        }
    }

    #[test]
    fn help_and_version_beat_the_errors_that_follow_them() {
        // glibc: the option loop prints and exits at `--help`/`--version`, so what follows
        // is never looked at (api-0.4 puts this order in the core)
        for args in [
            vec!["--help", "--definitely-invalid"],
            vec!["--version", "--definitely-invalid"],
            vec!["--he", "-q"],
            vec!["--ver", "--zero="],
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
                .starts_with("dirname: unrecognized option '--definitely-invalid'")
        );
        // and the same for the missing operand: `--help` alone prints, `dirname` alone fails
        assert_eq!(r(&["--help"]).code, 0);
        assert_eq!(r(&[]).code, 1);
    }

    #[test]
    fn help_lists_every_in_scope_option() {
        let text = help_text();
        assert!(text.contains("Usage: dirname [OPTION] NAME..."), "{text}");
        for o in [
            "-z, --zero",
            "--help",
            "--version",
            "end each output line with NUL, not newline",
        ] {
            assert!(text.contains(o), "{o} missing from --help:\n{text}");
        }
        assert!(
            version_text().starts_with("dirname (gvnix, GNU coreutils compatible) 9.4\n"),
            "{}",
            version_text()
        );
    }

    #[test]
    fn an_empty_operand_list_never_reaches_run() {
        // `parse()` rejects it, so `run()` can assume at least one name
        assert!(p(&["x"]).names.len() == 1);
    }
}
