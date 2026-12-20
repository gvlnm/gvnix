//! `comm`'s arguments: the option table and `parse` → [`CommArgs`].
//!
//! The table starts from upstream `uu_app()` (08 §1.1, approach 3) with three changes, each
//! recorded in `UPSTREAM.md`: the long options are declared in GNU's `long_options` order
//! (`src/comm.c:90-98`) because the core's ambiguity messages list candidates in declaration
//! order (04 §2), `--check-order`/`--nocheck-order` do not conflict (the reference lets the
//! last one win), and the two operands are one `operands` argument so `parse` can print
//! GNU's own operand messages.

use crate::upstream::comm::options;
use gvnix_applet_api::prelude::*;

/// How far the input's order is checked — GNU's `check_input_order` (`src/comm.c:68-76`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CheckOrder {
    /// Neither flag: check only after an unpairable line was seen, warn once per input,
    /// and finish with `input is not in sorted order` (exit 1).
    #[default]
    Default,
    /// `--check-order`: check every pair; the first disorder is fatal (exit 1).
    Enabled,
    /// `--nocheck-order`: never check.
    Disabled,
}

/// What `--help`/`--version` asked for. glibc prints from inside its option loop
/// (`case_GETOPT_HELP_CHAR` at `src/comm.c:487`) and exits, so it loses only to a value error
/// that came earlier in the same loop and beats the operand check that comes after it
/// (`src/comm.c:494-509`). Declared as ordinary flags for that reason; `head` and `env` do
/// the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

#[derive(Clone, Debug)]
pub struct CommArgs {
    /// `-1`, `-2`, `-3`: the columns whose lines are not printed.
    pub suppress: [bool; 3],
    pub check_order: CheckOrder,
    /// The column separator: `--output-delimiter=STR`, an empty STR being the NUL byte,
    /// `\t` with no option at all (see `upstream::comm::column_separator`).
    pub delim: Vec<u8>,
    /// `--total`: the summary line.
    pub total: bool,
    /// `-z`: NUL-terminated lines.
    pub zero: bool,
    /// FILE1 and FILE2, in order.
    pub operands: Vec<OsString>,
    /// `--help`/`--version`: print and finish, exit 0. Set only when no option *value* error
    /// came first, which is the reference's order inside its option loop.
    pub display: Option<Display>,
    /// A complaint the reference makes during option parsing and then exits: one message on
    /// the error port, exit 1, no usage text and nothing read. `None` normally.
    pub error: Option<&'static str>,
}

/// A flag with GNU's short and long spelling (`uu_app`'s `ArgAction::SetTrue` arguments).
fn flag(
    id: &'static str,
    short: Option<char>,
    long: Option<&'static str>,
    help: &'static str,
) -> Arg {
    let mut a = Arg::new(id).action(ArgAction::SetTrue).help(help);
    if let Some(c) = short {
        a = a.short(c);
    }
    if let Some(l) = long {
        a = a.long(l);
    }
    a
}

// upstream: vendor/uutils-coreutils/src/uu/comm/src/comm.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`uu_app`), adapted as described at the top of this file: GNU's long-option order, GNU's
// English help text (the same words as upstream's `locales/en-US.ftl`), no `default_value`
// for the separator (`column_separator` answers the empty case, as the reference does), and
// no `conflicts_with` between the order-check flags.
pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("comm")
        .version(<crate::Comm as AppletImpl>::META.version)
        .about(
            "Compare sorted files FILE1 and FILE2 line by line.\n\n\
             When FILE1 or FILE2 (not both) is -, read standard input.\n\n\
             With no options, produce three-column output. Column one contains\n\
             lines unique to FILE1, column two contains lines unique to FILE2,\n\
             and column three contains lines common to both files.",
        )
        .override_usage("comm [OPTION]... FILE1 FILE2")
        .after_help(
            "Note, comparisons honor the rules specified by 'LC_COLLATE'.\n\n\
             Examples:\n  comm -12 file1 file2  Print only lines present in both file1 and file2.\n\
             \x20 comm -3 file1 file2  Print lines in file1 not in file2, and vice versa.",
        )
        .infer_long_args(true)
        .args_override_self(true)
        .disable_help_flag(true)
        .disable_version_flag(true)
        // GNU's `-1`, `-2`, `-3` have no long name (their `optstring` is "123z",
        // `src/comm.c:447`), so they keep none here either.
        .arg(flag(
            COLUMN_1,
            Some('1'),
            None,
            "suppress column 1 (lines unique to FILE1)",
        ))
        .arg(flag(
            COLUMN_2,
            Some('2'),
            None,
            "suppress column 2 (lines unique to FILE2)",
        ))
        .arg(flag(
            COLUMN_3,
            Some('3'),
            None,
            "suppress column 3 (lines that appear in both files)",
        ))
        // The long options in the order of GNU's `long_options` (src/comm.c:90-98).
        .arg(flag(
            CHECK_ORDER,
            None,
            Some(CHECK_ORDER),
            "check that the input is correctly sorted, even if all input lines are pairable",
        ))
        .arg(flag(
            NO_CHECK_ORDER,
            None,
            Some(NO_CHECK_ORDER),
            "do not check that the input is correctly sorted",
        ))
        .arg(
            Arg::new(DELIMITER)
                .long(DELIMITER)
                .help("separate columns with STR")
                .value_name("STR")
                .value_parser(value_parser!(OsString))
                .allow_hyphen_values(true)
                .action(ArgAction::Append),
        )
        .arg(flag(TOTAL, None, Some(TOTAL), "output a summary"))
        .arg(
            flag(
                ZERO_TERMINATED,
                Some('z'),
                Some(ZERO_TERMINATED),
                "line delimiter is NUL, not newline",
            )
            .overrides_with(ZERO_TERMINATED),
        )
        .arg(flag(HELP, None, Some(HELP), "display this help and exit"))
        .arg(flag(
            VERSION,
            None,
            Some(VERSION),
            "output version information and exit",
        ))
        .arg(
            Arg::new(OPERANDS)
                .num_args(..)
                .value_name("FILE")
                .value_parser(value_parser!(OsString)),
        )
}

/// The long options in GNU's `long_options` order, with the option each resolves to
/// (`src/comm.c:90-98`). The core has already rejected the unknown and ambiguous
/// abbreviations the way glibc does (04 §2), so a prefix match here is enough.
const LONGS: &[(&str, LongOpt)] = &[
    ("check-order", LongOpt::Check),
    ("nocheck-order", LongOpt::NoCheck),
    ("output-delimiter", LongOpt::Other),
    ("total", LongOpt::Other),
    ("zero-terminated", LongOpt::Other),
    ("help", LongOpt::Other),
    ("version", LongOpt::Other),
];

enum LongOpt {
    Check,
    NoCheck,
    Other,
}

/// Whether `tok` is the (possibly abbreviated) long option `name`.
fn matches_long(tok: &[u8], name: &str) -> bool {
    let name = name.as_bytes();
    !tok.is_empty() && name.starts_with(tok)
}

/// The last `--check-order`/`--nocheck-order` in the arguments, which is the one that wins:
/// GNU's option loop assigns `check_input_order` on every occurrence (`src/comm.c:465-472`),
/// so `--check-order --nocheck-order` disables the check and the reverse enables it. Fresh
/// code (08 §1.1 approach 4) for one reason: clap's `SetTrue` flags say only that each was
/// given, and `--check-order`/`--nocheck-order` cannot be declared as conflicting because the
/// reference accepts both. `ctx.args` is what clap was given, without the reserved options
/// (04 §8), so this sees the same words the reference's `getopt_long` did.
fn check_order(args: &[OsString]) -> Option<CheckOrder> {
    let mut last = None;
    let mut only_operands = false;
    for a in args {
        let tok = a.as_encoded_bytes();
        if only_operands {
            continue;
        }
        if tok == b"--" {
            only_operands = true;
            continue;
        }
        let Some(long) = tok.strip_prefix(b"--") else {
            continue;
        };
        let long = long.split(|&c| c == b'=').next().unwrap_or_default();
        for (name, kind) in LONGS {
            if !matches_long(long, name) {
                continue;
            }
            match kind {
                LongOpt::Check => last = Some(CheckOrder::Enabled),
                LongOpt::NoCheck => last = Some(CheckOrder::Disabled),
                LongOpt::Other => {}
            }
            break;
        }
    }
    last
}

/// The values of every `--output-delimiter=STR`, in command-line order, as glibc saw them:
/// the rest of the word after `=`, or the next word on its own. clap gives the same bytes
/// for both spellings (`allow_hyphen_values` keeps `-1` a value, as `-o -1 x y` does in the
/// reference), so its `Append` values are used directly.
fn delimiters(m: &clap::ArgMatches) -> Vec<Vec<u8>> {
    m.get_many::<OsString>(options::DELIMITER)
        .map(|v| v.map(|s| s.as_encoded_bytes().to_vec()).collect())
        .unwrap_or_default()
}

pub fn parse(m: &clap::ArgMatches, ctx: &ParseCtx) -> Result<CommArgs, UsageError> {
    let operands: Vec<OsString> = m
        .get_many::<OsString>(options::OPERANDS)
        .map(|v| v.cloned().collect())
        .unwrap_or_default();
    let sep = crate::upstream::comm::column_separator(&delimiters(m));
    let error = sep.clone().err();
    // The reference's option loop is one pass in order, and both the delimiter check
    // (`src/comm.c:474-479`) and `--help`/`--version` (`case_GETOPT_HELP_CHAR`,
    // `src/comm.c:487`) are inside it, while the operand check follows it
    // (`src/comm.c:494-509`). The core has already cut argv at the first `--help`/`--version`
    // (04 §2, `registry.rs:193-199`), so what is in `m` is exactly the tokens that loop reached
    // before it printed: a value error there wins, `--help` wins over the operands, and nothing
    // after `--help` is looked at (`comm --help --bogus` prints the help).
    let display = display(m);
    if error.is_none() && display.is_none() {
        match operands.len() {
            0 => return Err(UsageError::new("missing operand")),
            1 => {
                return Err(UsageError::new(format!(
                    "missing operand after {}",
                    quote_name(&operands[0], QuoteStyle::Locale)
                )));
            }
            n if n > 2 => {
                return Err(UsageError::new(format!(
                    "extra operand {}",
                    quote_name(&operands[2], QuoteStyle::Locale)
                )));
            }
            _ => {}
        }
    }
    Ok(CommArgs {
        suppress: [
            m.get_flag(options::COLUMN_1),
            m.get_flag(options::COLUMN_2),
            m.get_flag(options::COLUMN_3),
        ],
        check_order: check_order(&ctx.args).unwrap_or_default(),
        delim: sep.unwrap_or_else(|_| vec![0]),
        total: m.get_flag(options::TOTAL),
        zero: m.get_flag(options::ZERO_TERMINATED),
        operands,
        display,
        error,
    })
}

/// Which display option the loop reached first. With the core's cut at the first
/// `--help`/`--version` at most one of the two can be set; the order here is GNU's `long_options`
/// order (`src/comm.c:96-97`).
fn display(m: &clap::ArgMatches) -> Option<Display> {
    if m.get_flag(options::HELP) {
        Some(Display::Help)
    } else if m.get_flag(options::VERSION) {
        Some(Display::Version)
    } else {
        None
    }
}

/// The `--help` text: the same rendering clap produced for the `ArgAction::Help` it replaces
/// (`head`'s `help_text`, the same bytes as before this change).
pub fn help_text() -> String {
    let mut t = command().render_help().to_string();
    if !t.ends_with('\n') {
        t.push('\n');
    }
    t
}

/// The `--version` text, from `command()`'s `name`/`version` — the core sets the same pair, so
/// this is what clap's `ArgAction::Version` printed.
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Comm as gvnix_applet_api::AppletImpl>::META)
}

/// The matches and the context for a unit test: the same arguments `parse` would get from
/// the dispatcher, including `ctx.args`, which the option scan reads.
#[cfg(test)]
pub fn matches_for(args: &[&str]) -> (clap::ArgMatches, ParseCtx) {
    let argv: Vec<OsString> = std::iter::once("comm".into())
        .chain(args.iter().map(OsString::from))
        .collect();
    let m = command().try_get_matches_from(&argv).expect("matches");
    let ctx = ParseCtx {
        args: argv[1..].to_vec(),
        ..Default::default()
    };
    (m, ctx)
}

#[cfg(test)]
pub fn p(args: &[&str]) -> Result<CommArgs, UsageError> {
    let (m, ctx) = matches_for(args);
    parse(&m, &ctx)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(args: &[&str]) -> CommArgs {
        p(args).expect("parse")
    }

    #[test]
    fn defaults() {
        let c = a(&["x", "y"]);
        assert_eq!(c.suppress, [false, false, false]);
        assert_eq!(c.check_order, CheckOrder::Default);
        assert_eq!(c.delim, b"\t".to_vec());
        assert!(!c.total);
        assert!(!c.zero);
        assert_eq!(c.operands, vec![OsString::from("x"), OsString::from("y")]);
        assert_eq!(c.display, None);
        assert_eq!(c.error, None);
    }

    #[test]
    fn the_three_column_flags_alone_and_clustered() {
        for (args, want) in [
            (vec!["-1", "x", "y"], [true, false, false]),
            (vec!["-2", "x", "y"], [false, true, false]),
            (vec!["-3", "x", "y"], [false, false, true]),
            (vec!["-12", "x", "y"], [true, true, false]),
            (vec!["-13", "x", "y"], [true, false, true]),
            (vec!["-23", "x", "y"], [false, true, true]),
            (vec!["-123", "x", "y"], [true, true, true]),
            (vec!["-321", "x", "y"], [true, true, true]),
            (vec!["-1", "-2", "x", "y"], [true, true, false]),
            // GNU's optstring has no `+`: options are still accepted after the operands,
            // and `--` ends them.
            (vec!["x", "y", "-1"], [true, false, false]),
            (vec!["-1", "x", "-2", "y"], [true, true, false]),
        ] {
            assert_eq!(a(&args).suppress, want, "{args:?}");
        }
        // After `--`, a `-1` is an operand, not a flag.
        let c = a(&["--", "-1", "-2"]);
        assert_eq!(c.suppress, [false, false, false]);
        assert_eq!(c.operands, vec![OsString::from("-1"), OsString::from("-2")]);
    }

    #[test]
    fn total_and_zero_terminated() {
        assert!(a(&["--total", "x", "y"]).total);
        assert!(
            a(&["x", "y", "--total"]).total,
            "options after operands, as GNU"
        );
        assert!(!a(&["x", "y"]).total);
        assert!(a(&["-z", "x", "y"]).zero);
        assert!(a(&["--zero-terminated", "x", "y"]).zero);
        assert!(
            a(&["--ze", "x", "y"]).zero,
            "abbreviated, as the reference infers"
        );
        assert!(a(&["-z", "-z", "x", "y"]).zero, "repeating changes nothing");
        let both = a(&["-z12", "x", "y"]);
        assert!(both.zero && both.suppress == [true, true, false]);
    }

    /// Measured with `cargo xtask gnu-run comm`: the last occurrence wins, and both spellings
    /// of a flag are accepted together.
    #[test]
    fn the_order_flags_take_turns_last_to_first() {
        assert_eq!(
            a(&["--check-order", "x", "y"]).check_order,
            CheckOrder::Enabled
        );
        assert_eq!(
            a(&["--nocheck-order", "x", "y"]).check_order,
            CheckOrder::Disabled
        );
        assert_eq!(
            a(&["--check-order", "--nocheck-order", "x", "y"]).check_order,
            CheckOrder::Disabled
        );
        assert_eq!(
            a(&["--nocheck-order", "--check-order", "x", "y"]).check_order,
            CheckOrder::Enabled
        );
        assert_eq!(
            a(&["--check-order", "--check-order", "x", "y"]).check_order,
            CheckOrder::Enabled
        );
        // Abbreviations, which the core resolves the way glibc does.
        assert_eq!(a(&["--ch", "x", "y"]).check_order, CheckOrder::Enabled);
        assert_eq!(a(&["--no", "x", "y"]).check_order, CheckOrder::Disabled);
        assert_eq!(
            a(&["--no", "--ch", "x", "y"]).check_order,
            CheckOrder::Enabled
        );
        // After `--`, they are operands.
        let after = a(&["--", "--check-order", "y"]);
        assert_eq!(after.check_order, CheckOrder::Default);
        assert_eq!(after.operands.len(), 2);
    }

    #[test]
    fn the_output_delimiter_in_every_spelling_glibc_allows() {
        assert_eq!(a(&["--output-delimiter=,", "x", "y"]).delim, b",".to_vec());
        assert_eq!(
            a(&["--output-delimiter", ",", "x", "y"]).delim,
            b",".to_vec()
        );
        assert_eq!(a(&["--ou=:", "x", "y"]).delim, b":".to_vec());
        // `--output-delimiter -1 x y`: the value starts with a hyphen, as measured.
        let hyphen = a(&["--output-delimiter", "-1", "x", "y"]);
        assert_eq!(hyphen.delim, b"-1".to_vec());
        assert!(!hyphen.suppress[0], "the value is not an option");
        // An empty STR is the NUL byte (GNU writes the C string's terminator).
        assert_eq!(a(&["--output-delimiter=", "x", "y"]).delim, vec![0]);
        // A multi-byte value is taken whole.
        assert_eq!(
            a(&["--output-delimiter=<>", "x", "y"]).delim,
            b"<>".to_vec()
        );
        // Repeating the same value is not an error; a different one is.
        assert_eq!(
            a(&["--output-delimiter=a", "--output-delimiter=a", "x", "y"]).delim,
            b"a".to_vec()
        );
        assert_eq!(
            a(&["--output-delimiter=a", "--output-delimiter=a", "x", "y"]).error,
            None
        );
        let bad = a(&["--output-delimiter=a", "--output-delimiter=b", "x", "y"]);
        assert_eq!(bad.error, Some("multiple output delimiters specified"));
        // The empty and a non-empty value differ, like GNU's `STREQ`.
        let bad = a(&["--output-delimiter=", "--output-delimiter=a", "x", "y"]);
        assert_eq!(bad.error, Some("multiple output delimiters specified"));
        // Only one side of the pair given: no error.
        assert_eq!(a(&["--output-delimiter=a", "x", "y"]).error, None);
    }

    /// The reference reports the delimiter problem and exits before it looks at the operands,
    /// so `--output-delimiter=a --output-delimiter=b` alone is not a missing-operand error.
    #[test]
    fn a_bad_delimiter_comes_before_the_operand_checks() {
        let c = a(&["--output-delimiter=a", "--output-delimiter=b"]);
        assert_eq!(c.error, Some("multiple output delimiters specified"));
        assert!(c.operands.is_empty());
        let c = a(&[
            "--output-delimiter=a",
            "--output-delimiter=b",
            "x",
            "y",
            "z",
        ]);
        assert_eq!(c.error, Some("multiple output delimiters specified"));
    }

    /// REQUIRED 1 (review round 1): `--help`/`--version` are plain flags, so `parse` can put the
    /// display where the reference's option loop puts it — after a value error it reached first
    /// (`src/comm.c:474-479` vs `case_GETOPT_HELP_CHAR` at `src/comm.c:487`), and before the
    /// operand check that follows the loop (`src/comm.c:494-509`). The core's cut at the first
    /// `--help`/`--version` (04 §2, `registry.rs:193-199`) is what makes that the only order
    /// `parse` can be asked about; the whole path is `run::tests::a_delimiter_error_before_help_is_still_an_error`,
    /// `run::tests::help_prints_and_exits_zero`, and the `comm-err-delimiters-before-help`,
    /// `comm-err-help-ends-options`, `comm-help-same-delimiter-twice` and `comm-help-alone`
    /// goldens.
    #[test]
    fn a_display_outranks_the_operand_check_but_not_a_value_error() {
        let c = a(&["--help"]);
        assert_eq!(c.display, Some(Display::Help));
        assert_eq!(c.error, None);
        assert!(c.operands.is_empty());
        let c = a(&["--version"]);
        assert_eq!(c.display, Some(Display::Version));
        // the same value twice is no error (`src/comm.c:475`), so this is the help
        let c = a(&["--output-delimiter=a", "--output-delimiter=a", "--help"]);
        assert_eq!(c.error, None);
        assert_eq!(c.display, Some(Display::Help));
        // a value error the loop reached first wins, and no operand is complained about
        let c = a(&[
            "--output-delimiter=a",
            "--output-delimiter=b",
            "--help",
            "x",
            "y",
        ]);
        assert_eq!(c.error, Some("multiple output delimiters specified"));
    }

    #[test]
    fn operand_counts_use_gnus_messages() {
        for (args, want) in [
            (vec![], "missing operand"),
            (vec!["-1"], "missing operand"),
            (vec!["x"], "missing operand after ‘x’"),
            (vec!["x", "y", "z"], "extra operand ‘z’"),
            (vec!["x", "y", "z", "w"], "extra operand ‘z’"),
            (vec!["-1", "--total", "x"], "missing operand after ‘x’"),
            (vec!["a b", "c", "d e"], "extra operand ‘d e’"),
        ] {
            let e = p(&args).expect_err("usage error");
            assert_eq!(e.message, want, "{args:?}");
        }
    }

    #[test]
    fn a_dash_is_an_operand_like_any_other() {
        let c = a(&["-", "-"]);
        assert_eq!(c.operands, vec![OsString::from("-"), OsString::from("-")]);
        assert!(!c.zero);
    }

    #[test]
    fn help_and_version_are_the_reference_options() {
        let help = command().render_help().to_string();
        for want in [
            "comm [OPTION]... FILE1 FILE2",
            "suppress column 1 (lines unique to FILE1)",
            "suppress column 2 (lines unique to FILE2)",
            "suppress column 3 (lines that appear in both files)",
            "--check-order",
            "--nocheck-order",
            "--output-delimiter",
            "--total",
            "--zero-terminated",
            "--help",
            "--version",
        ] {
            assert!(help.contains(want), "help must list {want:?}:\n{help}");
        }
        // `-1`, `-2`, `-3` have no long name; `--zero-terminated` has `-z`.
        assert!(!help.contains("--1") && !help.contains("--column"));
        let v = command().render_version().to_string();
        assert!(v.contains(crate::Comm::META.version), "{v}");
    }
}
