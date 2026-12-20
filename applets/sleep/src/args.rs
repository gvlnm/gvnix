use gvnix_applet_api::prelude::*;
use std::time::Duration;
// In-scope "flags" (spec card §2): there are none. Everything `sleep` takes is one or more
// NUMBER[SUFFIX] operands (s/m/h/d suffixes, fractions, several operands summed, `infinity`).
// Spec card §3: no GNU option of this command is out of scope, and GNU coreutils 9.4
// `sleep.c` has exactly two long options and no short ones:
//
//       --help     display this help and exit
//       --version  output version information and exit
//
// so `command()` declares those two as long-only flags and disables clap's automatic
// `-h`/`-V`: GNU rejects `sleep -h` and `sleep -V` with `invalid option -- 'h'` /
// `'V'` (checked with `cargo xtask gnu-run sleep -- -h`). The long options are declared in
// GNU's `long_options` order so the core's ambiguity wording matches glibc (04 §2).
//
// GNU's optstring has no leading `+`, so options are recognized anywhere:
// `sleep 0.1 --version` prints the version, and `sleep 0.1 -x` is `invalid option -- 'x'`
// (both checked with `cargo xtask gnu-run sleep`). No `trailing_var_arg` here, and the
// operands are ordinary clap values: a leading `-` makes an operand an option for GNU too
// (`sleep -1` is `invalid option -- '1'`), so it must be written `sleep -- -1` to be read
// as a number (which it then is not: a negative interval is invalid).

#[derive(Clone, Debug)]
pub struct SleepArgs {
    /// The intervals the NUMBER[SUFFIX] operands name, in operand order. GNU sleeps their
    /// sum, so this is kept as a list only so `describe`/tests can see each one.
    pub intervals: Vec<Duration>,
    /// Set instead when `--help` or `--version` was given as an option: GNU prints it and
    /// exits 0 without looking at the operands.
    pub display: Option<Display>,
}

impl SleepArgs {
    /// The total delay: upstream folds the operands with `Duration::saturating_add`, which
    /// is what GNU does (`sleep 1e300 1` never ends).
    pub fn total(&self) -> Duration {
        self.intervals
            .iter()
            .fold(Duration::ZERO, |acc, d| acc.saturating_add(*d))
    }
}

/// What a `--help`/`--version` option asks for (glibc handles both inside the option loop,
/// so they win over the missing-operand error and over anything that follows them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

// upstream: src/uu/sleep/src/sleep.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`mod options`) — the same id, so `command()`/`parse()` read as upstream's. `HELP` and
// `VERSION` are ours: upstream gets them from clap.
mod options {
    pub const NUMBER: &str = "NUMBER";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

// upstream: src/uu/sleep/src/sleep.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uu_app`),
// adapted: GNU's English help text instead of `uucore::translate!`, GNU's `long_options`
// order, `--help`/`--version` as long-only flags (clap's automatic `-h`/`-V` accept options
// GNU rejects), and no `.required(true)` on NUMBER: GNU's own message is
// `sleep: missing operand`, which `parse()` produces (upstream's requirement turns up as an
// upstream bug in UPSTREAM.md). Kept: `infer_long_args(true)`, `args_override_self(true)`,
// the `Append` NUMBER operand with its `NUMBER` value name and help text.
pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("sleep")
        .about("Delay for a specified amount of time.")
        .override_usage("sleep NUMBER[SUFFIX]...\n  or:  sleep OPTION")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .args_override_self(true)
        .infer_long_args(true)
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
            Arg::new(NUMBER)
                .value_name(NUMBER)
                .action(ArgAction::Append)
                .help(
                    "the time to wait, in seconds unless SUFFIX is m (minutes), h (hours) \
                       or d (days); several operands add up",
                )
                .value_parser(value_parser!(OsString)),
        )
        .after_help(
            "NUMBER may be a fraction (0.5), and a SUFFIX may be 's' (seconds, the \
             default), 'm' (minutes), 'h' (hours) or 'd' (days). 'inf' and 'infinity' \
             wait forever.\n\nGiven two or more operands, wait for the sum of their values.",
        )
}

/// The text of `sleep --help` (stdout, exit 0). G11 asks for every in-scope option to be
/// listed, not for GNU's bytes; the wording follows GNU's usage line and option rows.
pub fn help_text() -> String {
    command().render_help().to_string()
}

/// The text of `sleep --version` (stdout, exit 0). GNU prints its package and copyright;
/// gvnix names itself, as the `echo`, `basename` and `dirname` applets do.
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Sleep as gvnix_applet_api::AppletImpl>::META)
}

// upstream: src/uu/sleep/src/sleep.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`uumain` + `sleep()`), adapted: upstream's `filter_map` over `parse_time::from_str` with
// `show_error!` per bad operand and its final `UUsageError::new(1, "")` become the error
// list below; the same message text (`invalid time interval ‘x’`, one line per operand, each
// naming the program) and the same exit code 1 (`USAGE_EXIT`); the sum stays
// `Duration::saturating_add`, in `SleepArgs::total`; and `thread::sleep` becomes
// `ctx.sleep` in `run.rs` (spec card §7.1). Upstream sleeps only after all operands were
// accepted, and so do we: an invalid operand means no delay at all.
pub fn parse(m: &ArgMatches, _: &ParseCtx) -> Result<SleepArgs, UsageError> {
    use options::*;
    // glibc prints `--help`/`--version` from inside the option loop and exits, before it
    // looks at the operands (api-0.4 puts that order in the core).
    let display = if m.get_flag(HELP) {
        Some(Display::Help)
    } else if m.get_flag(VERSION) {
        Some(Display::Version)
    } else {
        None
    };
    if let Some(d) = display {
        return Ok(SleepArgs {
            intervals: Vec::new(),
            display: Some(d),
        });
    }
    // Every option error (`invalid option -- 'x'`, `unrecognized option '--foo'`,
    // `option '--help' doesn't allow an argument`, …) was reported by the core before clap
    // ran (04 §2). What is left here is GNU's own operand checks, in GNU's order:
    //   if (optind == argc) error (0, 0, "missing operand");
    //   then one report per interval that does not parse, and no sleeping.
    let operands: Vec<&OsString> = m
        .get_many::<OsString>(NUMBER)
        .map_or_else(Vec::new, |v| v.collect());
    if operands.is_empty() {
        return Err(UsageError::new("missing operand"));
    }
    let mut intervals = Vec::with_capacity(operands.len());
    let mut bad: Vec<String> = Vec::new();
    for o in &operands {
        match crate::upstream::from_str(o.as_os_str()) {
            Ok(d) => intervals.push(d),
            Err(_) => bad.push(quote_name(o.as_os_str(), QuoteStyle::Locale)),
        }
    }
    if !bad.is_empty() {
        // GNU prefixes every line after the first with the program name, and the core adds
        // the first prefix plus the "Try …" line (04 §2).
        let prog = crate::Sleep::META.name;
        let lines: Vec<String> = bad
            .iter()
            .map(|q| format!("invalid time interval {q}"))
            .collect();
        return Err(UsageError::new(lines.join(&format!("\n{prog}: "))));
    }
    Ok(SleepArgs {
        intervals,
        display: None,
    })
}

/// What the core hands `parse()`: the arguments of this invocation (04 §8; api-0.4 also
/// ends them at a `--help`/`--version`). `parse()` does not read them: every option in what
/// it is given is already validated. The tests build a `ParseCtx` the way the core does.
#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "sleep".into(),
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
        .try_get_matches_from(std::iter::once("sleep").chain(args.iter().copied()))
        .unwrap_or_else(|e| panic!("clap must accept {args:?}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> SleepArgs {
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
        gvnix_applet_api::testing::run::<crate::Sleep>(args, b"")
    }

    fn secs(args: &[&str]) -> Vec<Duration> {
        p(args).intervals
    }

    /// G3 item 1: the operand list, in order, several at a time.
    #[test]
    fn operands_are_read_in_order() {
        assert_eq!(p(&["0"]).intervals, [Duration::ZERO]);
        assert_eq!(p(&["1"]).intervals, [Duration::from_secs(1)]);
        assert_eq!(
            p(&["0.1", "1s", "2m"]).intervals,
            [
                Duration::from_millis(100),
                Duration::from_secs(1),
                Duration::from_secs(120)
            ]
        );
        // an operand spelled like an option is an operand after `--`, and still an interval
        // (`-1` is a *negative* one, which GNU rejects)
        assert_eq!(err(&["--", "-1"]).message, "invalid time interval ‘-1’");
        assert_eq!(p(&["1", "--", "-0"]).intervals.len(), 2);
        assert_eq!(p(&["0"]).display, None);
    }

    #[test]
    fn the_total_saturates_like_gnu() {
        assert_eq!(p(&["1", "2", "3"]).total(), Duration::from_secs(6));
        assert_eq!(
            p(&["0.001m", "0.01s"]).total(),
            Duration::from_millis(70),
            "the spec card's §8 sum"
        );
        assert_eq!(p(&["1e300", "1"]).total(), Duration::MAX);
        assert_eq!(p(&["inf"]).total(), Duration::MAX);
    }

    #[test]
    fn suffixes_fractions_and_hex_are_accepted() {
        assert_eq!(secs(&["0.01"]), [Duration::from_millis(10)]);
        assert_eq!(secs(&["1m"]), [Duration::from_secs(60)]);
        assert_eq!(secs(&["1h"]), [Duration::from_secs(3600)]);
        assert_eq!(secs(&["1d"]), [Duration::from_secs(86400)]);
        assert_eq!(secs(&["1e2"]), [Duration::from_secs(100)]);
        assert_eq!(secs(&["0x1.8p3"]), [Duration::from_secs(12)]);
        assert_eq!(secs(&["infinity"]), [Duration::MAX]);
    }

    #[test]
    fn an_invalid_operand_is_gnus_message() {
        // one operand: the core adds `sleep: ` and the "Try …" line
        assert_eq!(err(&["x"]).message, "invalid time interval ‘x’");
        assert_eq!(err(&[""]).message, "invalid time interval ‘’");
        // a negative interval is only reachable as an operand through `--` (04 §2: the core
        // reads a leading `-` as an option, exactly as glibc does)
        assert_eq!(err(&["--", "-1"]).message, "invalid time interval ‘-1’");
        assert_eq!(err(&["1y"]).message, "invalid time interval ‘1y’");
        assert_eq!(err(&["1S"]).message, "invalid time interval ‘1S’");
        assert_eq!(err(&["0.1s "]).message, "invalid time interval ‘0.1s ’");
        // control bytes and a backslash are escaped the way GNU quotes them (04 §4)
        assert_eq!(err(&[" "]).message, "invalid time interval ‘ ’");
        assert_eq!(err(&["\t"]).message, "invalid time interval ‘\\t’");
        assert_eq!(
            err(&["\n0.1s \n "]).message,
            "invalid time interval ‘\\n0.1s \\n ’"
        );
    }

    /// GNU reports every bad operand, in order, before it exits — it never sleeps.
    #[test]
    fn every_bad_operand_is_reported() {
        let e = err(&["abc", "100000.0", "1years", " "]);
        assert_eq!(
            e.message,
            "invalid time interval ‘abc’\nsleep: invalid time interval ‘1years’\nsleep: \
             invalid time interval ‘ ’"
        );
        // and one good operand among them does not make the run sleep
        let out = r(&["abc", "100000.0"]);
        assert_eq!(out.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            "sleep: invalid time interval ‘abc’\nTry 'sleep --help' for more information.\n"
        );
    }

    #[test]
    fn missing_operand_is_a_usage_error() {
        for a in [&[][..], &["--"][..]] {
            assert_eq!(err(a).message, "missing operand", "{a:?}");
        }
    }

    #[test]
    fn double_dash_ends_option_processing() {
        // after `--` everything is an operand, even something that spells an option
        assert_eq!(
            err(&["--", "--help"]).message,
            "invalid time interval ‘--help’"
        );
        assert_eq!(err(&["--", "-x"]).message, "invalid time interval ‘-x’");
        // and a `-` alone is an operand for glibc, not an option
        assert_eq!(err(&["-"]).message, "invalid time interval ‘-’");
        assert_eq!(err(&["--", "-"]).message, "invalid time interval ‘-’");
    }

    #[test]
    fn help_and_version_flags_are_reported_to_parse() {
        for f in ["--help", "--he", "--h"] {
            assert_eq!(p(&[f]).display, Some(Display::Help), "{f}");
            assert_eq!(p(&[f, "0.1"]).display, Some(Display::Help), "{f}");
        }
        for f in ["--version", "--ver", "--v"] {
            assert_eq!(p(&[f]).display, Some(Display::Version), "{f}");
        }
        // an operand that merely spells one of them is an operand (and `--help` is not a
        // number: it is GNU's `invalid time interval ‘--help’`, see the `--` test below)
        assert_eq!(p(&["--", "0"]).display, None);
    }

    /// The usage errors the *core* prints, at run level: GNU's words, GNU's exit code (1
    /// for `sleep`, which is `USAGE_EXIT`).
    #[test]
    fn option_errors_are_gnu_words_at_run_level() {
        for (args, want) in [
            (vec!["-x"], "invalid option -- 'x'"),
            // options are recognized anywhere: GNU's optstring has no leading `+`
            (vec!["0.1", "-x"], "invalid option -- 'x'"),
            (vec!["-1"], "invalid option -- '1'"),
            (vec!["-h"], "invalid option -- 'h'"),
            (vec!["-V"], "invalid option -- 'V'"),
            (
                vec!["--definitely-invalid"],
                "unrecognized option '--definitely-invalid'",
            ),
            // glibc: `--s` is not a prefix of any of sleep's long options
            (vec!["--s"], "unrecognized option '--s'"),
            (
                vec!["--help=x"],
                "option '--help' doesn't allow an argument",
            ),
            (
                vec!["--version="],
                "option '--version' doesn't allow an argument",
            ),
        ] {
            let e = r(&args);
            assert_eq!(e.code, 1, "{args:?}");
            assert!(e.stdout.is_empty(), "{args:?}");
            let want = format!("sleep: {want}\nTry 'sleep --help' for more information.\n");
            assert_eq!(String::from_utf8_lossy(&e.stderr), want, "{args:?}");
        }
    }

    #[test]
    fn help_and_version_beat_the_errors_that_follow_them() {
        // glibc: the option loop prints and exits at `--help`/`--version`, so what follows
        // is never looked at (api-0.4 puts this order in the core) — and GNU really does
        // accept an option after an operand: `sleep 0.1 --version` prints the version.
        for args in [
            vec!["--help", "--definitely-invalid"],
            vec!["--version", "-x"],
            vec!["0.1", "--version"],
            vec!["--he"],
            vec!["--ver"],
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
                .starts_with("sleep: unrecognized option '--definitely-invalid'")
        );
        // and the same for the missing operand: `--help` alone prints, `sleep` alone fails
        assert_eq!(r(&["--help"]).code, 0);
        assert_eq!(r(&[]).code, 1);
    }

    #[test]
    fn help_lists_every_in_scope_option() {
        let text = help_text();
        assert!(text.contains("Usage: sleep NUMBER[SUFFIX]..."), "{text}");
        for o in ["--help", "--version", "display this help and exit"] {
            assert!(text.contains(o), "{o} missing from --help:\n{text}");
        }
        assert!(
            version_text().starts_with("sleep (gvnix, GNU coreutils compatible) 9.4\n"),
            "{}",
            version_text()
        );
    }

    /// An in-process run of a *short* interval: what matters here is that the applet
    /// produces no output and exits 0 (its effect is the delay itself). Longer intervals are
    /// covered by the golden and ported tests, which run the real binary.
    #[test]
    fn a_valid_interval_writes_nothing() {
        for args in [
            vec!["0"],
            vec!["0.000001"],
            vec!["0.001s", "0.001s"],
            vec!["--", "+0.001"],
        ] {
            let out = r(&args);
            assert_eq!(
                out.code,
                0,
                "{args:?} stderr: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            assert!(out.stdout.is_empty(), "{args:?}");
            assert!(out.stderr.is_empty(), "{args:?}");
        }
    }
}
