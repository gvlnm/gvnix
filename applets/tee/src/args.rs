use crate::upstream::tee::options;
use crate::upstream::tee::{
    ModeEvent, OutputErrorMode, match_mode, mode_error_message, mode_events,
};
use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2), from GNU coreutils 9.4 `tee.c` `long_options` in table
// order, which is also upstream `uu_app()`'s order:
//   -a, --append                append to the given FILEs, do not overwrite
//   -i, --ignore-interrupts     ignore interrupt signals
//   -p                          operate in a more appropriate MODE with pipes.
//       --output-error[=MODE]   set behavior on write error.  See MODE below
//       --help                  display this help and exit
//       --version               output version information and exit
//   FILE…                       files to write ("-" is a file name, POSIX)
//
// `-h`/`-V` are NOT declared: GNU's optstring is `"aip"`, so `tee -h` is
// `invalid option -- 'h'` and `tee -V` the same (measured with `cargo xtask gnu-run tee`);
// `--help`/`--version` are declared as long-only `SetTrue` flags with the ids `help` and
// `version`, which is how 04 §2 keeps clap's automatic `-h`/`-V` away (the pattern
// `basename`, `dirname`, `fold`, `seq` and `uname` use).

/// 04 §2: the core treats a `SetTrue` flag with one of these ids as glibc's
/// `--help`/`--version` (it ends option processing), which is what lets `command()`
/// disable clap's automatic `-h`/`-V`.
pub const HELP: &str = options::HELP;
pub const VERSION: &str = options::VERSION;

/// What a `--help`/`--version` option asks for. glibc prints and exits from inside the
/// option loop, so nothing after it is looked at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

#[derive(Clone, Debug)]
pub struct TeeArgs {
    pub files: Vec<OsString>,
    pub append: bool,
    pub ignore_interrupts: bool,
    /// The `--output-error` MODE in effect, or `None` for GNU's default
    /// (`output_error_sigpipe`: die of `SIGPIPE` on a pipe error).
    pub mode: Option<OutputErrorMode>,
    pub display: Option<Display>,
}

// upstream: src/uu/tee/src/cli.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uu_app`),
// adapted as marked here and recorded in UPSTREAM.md.
pub fn command() -> clap::Command {
    clap::Command::new("tee") // [adapted: `uucore::util_name()` -> the applet name]
        .about("Copy standard input to each FILE, and also to standard output.") // [adapted: translate!("tee-about") -> the reference's English text]
        .override_usage("tee [OPTION]... [FILE]...") // [adapted: `format_usage(translate!("tee-usage"))` -> GNU's own usage line]
        // GNU's layout: usage, summary, options. clap's default puts the summary first, so
        // the template is the house one (`applets/head/src/args.rs:107`).
        .help_template("{usage-heading} {usage}\n\n{about-with-newline}\n{options}\n{after-help}")
        // [adapted: `translate!("tee-after-help")` -> GNU's MODE block, which is what
        // `--output-error` needs explained, plus the reference's note on `-`.]
        .after_help(
            "MODE determines behavior with write errors on the outputs:\n  \
             warn           diagnose errors writing to any output\n  \
             warn-nopipe    diagnose errors writing to any output not a pipe\n  \
             exit           exit on error writing to any output\n  \
             exit-nopipe    exit on error writing to any output not a pipe\n\
             The default MODE for the -p option is 'warn-nopipe'.\n\
             With \"nopipe\" MODEs, exit immediately if all outputs become broken pipes.\n\
             The default operation when --output-error is not specified, is to\n\
             exit immediately on error writing to a pipe, and diagnose errors\n\
             writing to non pipe outputs.\n\n\
             With no FILE, or when FILE is -, read standard input. A FILE named - is\n\
             written as a file named -, as POSIX requires.",
        )
        .infer_long_args(true)
        // [adapted: upstream keeps clap's `-h`/`--help` with `ArgAction::HelpLong`; GNU has
        // no `-h` and prints its help from the option loop, so both are declared as flags
        // below and printed by `run` (04 §2).]
        .disable_help_flag(true)
        .disable_version_flag(true)
        .args_override_self(true) // [adapted: getopt accepts a repeated option; clap 4 refuses it without this]
        .arg(
            Arg::new(options::APPEND)
                .long(options::APPEND)
                .short('a')
                .help("append to the given FILEs, do not overwrite")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(options::IGNORE_INTERRUPTS)
                .long(options::IGNORE_INTERRUPTS)
                .short('i')
                .help("ignore interrupt signals")
                .action(ArgAction::SetTrue),
        )
        // [adapted: upstream's `Arg::new(options::IGNORE_PIPE_ERRORS).short('p')`, kept as
        // its own id so the core's glibc model knows `-p` takes no argument (with
        // `--output-error`'s optional argument on the same id, `-p=x` would be accepted
        // instead of GNU's `invalid option -- '='`). `parse` puts the two back together in
        // glibc's order, as GNU's single `output_error` variable does.]
        .arg(
            Arg::new(options::IGNORE_PIPE_ERRORS)
                .short('p')
                .help("operate in a more appropriate MODE with pipes")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(options::OUTPUT_ERROR)
                .long(options::OUTPUT_ERROR)
                .value_name("MODE")
                .require_equals(true)
                .num_args(0..=1)
                .default_missing_value("warn-nopipe")
                .help("set behavior on write error. See MODE below") // [adapted: PossibleValues -> a plain string, so a bad MODE gets GNU's argmatch message]
                .value_parser(value_parser!(String)),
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
            Arg::new(options::FILE)
                .hide(true)
                .action(ArgAction::Append)
                .value_parser(value_parser!(OsString)), // [adapted: paths are bytes (04 §8)]
        )
}

// upstream: src/uu/tee/src/tee.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uumain`'s
// option mapping), adapted: the mode is read from the arguments in glibc's order
// (`mode_events`) because GNU assigns one variable from both `-p` and `--output-error`,
// last occurrence winning, and a bad MODE is argmatch's error, not clap's.
pub fn parse(m: &clap::ArgMatches, ctx: &ParseCtx) -> Result<TeeArgs, UsageError> {
    let mut mode = None;
    for ev in mode_events(&ctx.args) {
        match ev {
            // tee.c `case 'p':` with no optarg: `output_error = output_error_warn_nopipe`.
            ModeEvent::Implicit => mode = Some(OutputErrorMode::WarnNoPipe),
            ModeEvent::Mode(text) => match match_mode(&text) {
                Ok(md) => mode = Some(md),
                Err(e) => {
                    return Err(UsageError::new(mode_error_message(
                        e,
                        &text,
                        "--output-error",
                    )));
                }
            },
        }
    }
    let display = if m.get_flag(HELP) {
        Some(Display::Help)
    } else if m.get_flag(VERSION) {
        Some(Display::Version)
    } else {
        None
    };
    Ok(TeeArgs {
        files: m
            .get_many::<OsString>(options::FILE)
            .map(|v| v.cloned().collect())
            .unwrap_or_default(),
        append: m.get_flag(options::APPEND),
        ignore_interrupts: m.get_flag(options::IGNORE_INTERRUPTS),
        mode,
        display,
    })
}

/// The text of `tee --help` (stdout, exit 0): clap's rendering of `command()`, whose
/// usage line and option rows follow GNU's. G11 checks that every in-scope option is here.
pub fn help_text() -> String {
    command().render_help().to_string()
}

/// The text of `tee --version`, in GNU's shape with our identity in it.
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Tee as gvnix_applet_api::AppletImpl>::META)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> TeeArgs {
        let m = command().try_get_matches_from(args);
        let m = m.expect("valid args");
        let ctx = ParseCtx {
            prog: "tee".into(),
            args: args.iter().skip(1).map(OsString::from).collect(),
            ..Default::default()
        };
        parse(&m, &ctx).expect("parse")
    }

    #[test]
    fn default_arguments() {
        let a = p(&["tee"]);
        assert!(a.files.is_empty());
        assert!(!a.append);
        assert!(!a.ignore_interrupts);
        assert_eq!(a.mode, None);
        assert_eq!(a.display, None);
    }

    #[test]
    fn every_in_scope_flag() {
        assert!(p(&["tee", "-a"]).append);
        assert!(p(&["tee", "--append"]).append);
        assert!(p(&["tee", "-i"]).ignore_interrupts);
        assert!(p(&["tee", "--ignore-interrupts"]).ignore_interrupts);
        assert_eq!(p(&["tee", "-p"]).mode, Some(OutputErrorMode::WarnNoPipe));
        for (flag, want) in [
            ("--output-error", OutputErrorMode::WarnNoPipe),
            ("--output-error=warn", OutputErrorMode::Warn),
            ("--output-error=warn-nopipe", OutputErrorMode::WarnNoPipe),
            ("--output-error=exit", OutputErrorMode::Exit),
            ("--output-error=exit-nopipe", OutputErrorMode::ExitNoPipe),
        ] {
            assert_eq!(p(&["tee", flag]).mode, Some(want), "{flag}");
            assert_eq!(
                p(&["tee", flag, "f"]).mode,
                Some(want),
                "{flag} with a file"
            );
        }
    }

    #[test]
    fn combined_short_flags_and_clusters() {
        let a = p(&["tee", "-ai", "f"]);
        assert!(a.append && a.ignore_interrupts);
        assert_eq!(a.files, vec![OsString::from("f")]);
        let a = p(&["tee", "-api", "f"]);
        assert!(a.append && a.ignore_interrupts);
        assert_eq!(a.mode, Some(OutputErrorMode::WarnNoPipe));
        assert_eq!(
            p(&["tee", "-p", "-p"]).mode,
            Some(OutputErrorMode::WarnNoPipe)
        );
    }

    #[test]
    fn long_options_may_be_abbreviated_as_glibc_does() {
        assert!(p(&["tee", "--appe"]).append);
        assert!(p(&["tee", "--ignore-i"]).ignore_interrupts);
        assert_eq!(
            p(&["tee", "--output-e"]).mode,
            Some(OutputErrorMode::WarnNoPipe)
        );
        assert_eq!(
            p(&["tee", "--outp=exit-nopipe"]).mode,
            Some(OutputErrorMode::ExitNoPipe)
        );
        // a prefix of the MODE itself, as argmatch allows
        assert_eq!(
            p(&["tee", "--output-error=exit-"]).mode,
            Some(OutputErrorMode::ExitNoPipe)
        );
    }

    #[test]
    fn the_last_mode_wins_whichever_spelling_comes_last() {
        // GNU keeps one `output_error` variable; both spellings assign it (tee.c `case 'p'`).
        assert_eq!(
            p(&["tee", "--output-error=warn", "-p"]).mode,
            Some(OutputErrorMode::WarnNoPipe)
        );
        assert_eq!(
            p(&["tee", "-p", "--output-error=warn"]).mode,
            Some(OutputErrorMode::Warn)
        );
        assert_eq!(
            p(&["tee", "--output-error=warn", "--output-error=exit"]).mode,
            Some(OutputErrorMode::Exit)
        );
    }

    #[test]
    fn files_are_kept_in_order_and_dash_is_a_file() {
        let a = p(&["tee", "b", "-", "a b", "--", "-i", "-"]);
        assert_eq!(
            a.files,
            vec![
                OsString::from("b"),
                "-".into(),
                "a b".into(),
                "-i".into(),
                "-".into()
            ]
        );
        assert!(!a.ignore_interrupts, "-- ends option parsing");
        // an optional argument never takes the next argument
        let a = p(&["tee", "--output-error", "f"]);
        assert_eq!(a.mode, Some(OutputErrorMode::WarnNoPipe));
        assert_eq!(a.files, vec![OsString::from("f")]);
    }

    #[test]
    fn a_repeated_option_is_allowed() {
        assert!(p(&["tee", "-a", "-a", "f"]).append);
        assert!(p(&["tee", "-i", "-i"]).ignore_interrupts);
        assert_eq!(
            p(&["tee", "-p", "f", "-p"]).mode,
            Some(OutputErrorMode::WarnNoPipe)
        );
        // `--append=x` is the core's error, not clap's: GNU says
        // `option '--append' doesn't allow an argument` (04 §2), so the option table must
        // say that `-a`/`-i`/`-p` take no value.
        assert!(
            command()
                .try_get_matches_from(["tee", "--append=1"])
                .is_err()
        );
    }

    #[test]
    fn a_bad_mode_is_gnu_s_argmatch_message() {
        // `cargo xtask gnu-run tee -- --output-error=bogus`
        let m = command()
            .try_get_matches_from(["tee", "--output-error=bogus"])
            .expect("clap takes any text; the reference's words come from parse");
        let ctx = ParseCtx {
            prog: "tee".into(),
            args: vec!["--output-error=bogus".into()],
            ..Default::default()
        };
        let e = parse(&m, &ctx).expect_err("refused");
        assert_eq!(
            e.message,
            "invalid argument ‘bogus’ for ‘--output-error’\n\
             Valid arguments are:\n  - ‘warn’\n  - ‘warn-nopipe’\n  - ‘exit’\n  - ‘exit-nopipe’"
        );
        let m = command()
            .try_get_matches_from(["tee", "--output-error=w"])
            .expect("clap");
        let e = parse(
            &m,
            &ParseCtx {
                prog: "tee".into(),
                args: vec!["--output-error=w".into()],
                ..Default::default()
            },
        )
        .expect_err("refused");
        assert!(
            e.message
                .starts_with("ambiguous argument ‘w’ for ‘--output-error’"),
            "{}",
            e.message
        );
    }

    #[test]
    fn help_and_version_are_long_only() {
        assert_eq!(p(&["tee", "--help"]).display, Some(Display::Help));
        assert_eq!(p(&["tee", "--version"]).display, Some(Display::Version));
        assert_eq!(p(&["tee", "--vers"]).display, Some(Display::Version));
        // the core refuses `-h`/`-V` with GNU's message because they are not declared
        assert!(command().try_get_matches_from(["tee", "-h"]).is_err());
        assert!(command().try_get_matches_from(["tee", "-V"]).is_err());
        assert_eq!(p(&["tee", "--help", "f"]).display, Some(Display::Help));
    }

    #[test]
    fn help_text_lists_every_in_scope_option() {
        let h = help_text();
        for o in [
            "-a",
            "--append",
            "-i",
            "--ignore-interrupts",
            "-p",
            "--output-error",
        ] {
            assert!(h.contains(o), "--help must list {o}");
        }
        assert!(
            h.contains("warn-nopipe") && h.contains("exit-nopipe"),
            "MODE"
        );
        // GNU's layout, and every other applet's: the usage line first, then the summary
        // (`tee --help` in coreutils 9.4 starts the same way).
        assert!(
            h.starts_with("Usage: tee [OPTION]... [FILE]...\n\nCopy standard input"),
            "{h}"
        );
        assert!(
            version_text().starts_with("tee (gvnix, GNU coreutils compatible) 9.4\n"),
            "{}",
            version_text()
        );
    }
}
