use crate::upstream::expand::{Event, TabStops, option_events};
use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2, `docs/applets/expand.md`), declared from upstream's
// `uu_app()` in `src/uu/expand/src/expand.rs`. Two rows of the card are GNU's and not
// upstream's: `--tabs=N`/`--tabs=LIST` is *one* option (`-t`, whose value is either
// spelling), and the obsolete `-<N>` form is declared as the ten digit shorts, as
// `applets/fold/src/args.rs` declares its obsolete widths.
//
// `-U`/`--no-utf8` is NOT declared: GNU coreutils 9.4 has no such option (its optstring is
// `"it:0::1::2::3::4::5::6::7::8::9::"`), and the card puts it out of scope (§3) because
// upstream's `convert_col/convert_byte` machinery has no reference counterpart. `-h`/`-V`
// are not declared either — `expand -h` is `invalid option -- 'h'` in the reference — so
// `--help`/`--version` are long-only, the pattern fold/seq/uname/basename use (04 §2).
//
// Multiple `-t` are NOT an override here, which is where this applet departs from upstream
// (`args_override_self(true)` in `uu_app()`): GNU's `parse_tab_stops` appends to one list
// kept for the whole invocation, so `expand -t 4 -t 8` uses the stops 4 and 8 and
// `expand -t 8 -t 4` is `tab sizes must be ascending`. Measured with `cargo xtask gnu-run
// expand`; `expand -t 4 -t 8` prints two tab stops and both `-t` occurrences reach
// `parse` through `option_events`, not through `ArgMatches` (see there).

/// 04 §2: the core treats a `SetTrue` flag with one of these ids as glibc's
/// `--help`/`--version` (it ends option processing), which is what lets `command()`
/// disable clap's automatic `-h`/`-V`.
pub const HELP: &str = "help";
pub const VERSION: &str = "version";

/// Ids for the ten obsolete `-NUM` option characters (see `command`).
const OBS_IDS: [&str; 10] = [
    "obs-0", "obs-1", "obs-2", "obs-3", "obs-4", "obs-5", "obs-6", "obs-7", "obs-8", "obs-9",
];

/// The same ten option characters as a flat list, for [`Applet::INLINE_SHORT_VALUES`]
/// (04 §2, api-0.45): expand's optstring spells every digit `N::`, so the value of one of
/// these shorts is *the rest of its own word* — the core then hands clap `-N=rest` and its
/// glibc-style check does not read what follows the digit as more option characters
/// (`expand -4x` is the tab list `4x` → `tab size contains invalid character(s): ‘x’`, not
/// `invalid option -- 'x'`; measured against the reference).
pub const OBS_LETTERS: &[char] = &['0', '1', '2', '3', '4', '5', '6', '7', '8', '9'];

/// What the invocation asked for instead of expanding anything. glibc prints from inside
/// the option loop and `exit`s, so it wins over anything after it and loses only to a tab
/// value it died on before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

#[derive(Clone, Debug)]
pub struct ExpandArgs {
    /// `-i`: convert only the tabs before the first non-blank of the line.
    pub initial: bool,
    /// What GNU's option loop accumulated: the explicit stops, the `/N` (`extend`) and
    /// `+N` (`increment`) values, and nothing else — the repeat distance is derived by
    /// `TabStops::finish`, the counterpart of `finalize_tab_stops`.
    pub stops: TabStops,
    pub operands: Vec<OsString>,
    /// `--help`/`--version` requested: print and exit 0, without looking at the operands.
    pub display: Option<Display>,
    /// What the reference printed before it `exit (EXIT_FAILURE)`s: the fatal
    /// `parse_tab_stops` message(s) from inside the loop, or `validate_tab_stops` after it
    /// (never both — the first ends the program). Reported by `run` as error records with
    /// exit 1, because GNU's messages carry no `Try 'expand --help'` line, which the core
    /// adds to a plain `UsageError`. Empty in the normal case. With `ctx.options_cut`
    /// (api-0.80) the same messages come back from `parse` as `UsageError::fatal`s — see
    /// `parse` and NOTES.md, "In-loop and post-loop checks".
    pub tab_error: Vec<String>,
}

// upstream: src/uu/expand/src/expand.rs@dc1efd89 (`uu_app`), adapted as marked and
// recorded in UPSTREAM.md.
pub fn command() -> clap::Command {
    clap::Command::new("expand") // [adapted: `uucore::util_name()` -> the applet name]
        .about("convert tabs in each FILE to spaces, writing to standard output") // [adapted: translate!("expand-about") -> English, in GNU's own words]
        .override_usage("expand [OPTION]... [FILE]...") // [adapted: `format_usage(translate!("expand-usage"))` -> GNU's usage line]
        // [adapted: upstream leaves clap's automatic `-h`/`-V`. GNU's expand has only the
        // two long options (`expand -h` -> `invalid option -- 'h'`), so they are disabled
        // here and declared long-only below.]
        .disable_help_flag(true)
        .disable_version_flag(true)
        // [added: GNU's help prints the tab-list grammar under the options; clap's template
        // has no place for it, so it goes here. The `-N` line documents the obsolete
        // spelling, which is part of this applet's interface (card §2) and which GNU's own
        // help does not mention.]
        .help_template("{about}\n\nUsage: {usage}\n\nOptions:\n{options}\n\nWith no FILE, or when FILE is -, read standard input.\n\nThe last tab position of a LIST may be prefixed with '/' to give the\ntab size to use after the last explicitly specified tab stop, or with '+' to\nalign the remaining tab stops relative to that stop instead of column 0.\nA LIST item may be separated by a comma or by blanks; the stops must ascend.\n\nA -N (for example -4) is the obsolete spelling of -t N.")
        .infer_long_args(true)
        // [adapted: getopt tolerates a repeated option; for expand it is not an override
        // but an append (see the note at the top of this file), which `option_events`
        // implements on the raw arguments. For clap this only keeps `-t 4 -t 8` from being
        // reported as a duplicate.]
        .args_override_self(true)
        .arg(
            Arg::new(crate::upstream::expand::options::INITIAL)
                .short('i')
                .long("initial")
                .help("do not convert tabs after non blanks")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(crate::upstream::expand::options::TABS)
                .short('t')
                .long("tabs")
                .value_name("LIST")
                .help("have tabs LIST characters apart, not 8; or a comma separated list of tab positions")
                // A token taken as the value of `-t` is an argument, never an option:
                // `expand -t -4` is the tab list `-4`, and `expand -t --help` is the tab
                // list `--help`, not the help (both measured against the reference).
                .allow_hyphen_values(true)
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
            Arg::new(crate::upstream::expand::options::FILE)
                .hide(true)
                .action(ArgAction::Append)
                .value_parser(value_parser!(OsString)), // [adapted: paths are bytes]
        )
        // [added: expand's obsolete `-NUM` form — the optstring
        // "it:0::1::…9::" makes every digit an option character with an *optional attached
        // argument*. Declared as such (with `OBS_LETTERS` in `INLINE_SHORT_VALUES`, 04 §2
        // api-0.45) so the core's glibc-style check stops the cluster at the digit and clap
        // gets `-N=rest`; the tab text itself is taken from the raw arguments in `parse`
        // (upstream rewrites such an argument to `--tabs=rest` in `handle_obsolete`
        // instead).]
        .args(OBS_IDS.iter().zip(b'0'..=b'9').map(|(id, d)| {
            Arg::new(*id)
                .short(d as char)
                .num_args(0..=1)
                .require_equals(true)
                .default_missing_value("")
                .value_parser(value_parser!(String))
                .hide(true)
        }))
}

pub fn parse(m: &clap::ArgMatches, ctx: &ParseCtx) -> Result<ExpandArgs, UsageError> {
    let operands: Vec<OsString> = m
        .get_many::<OsString>(crate::upstream::expand::options::FILE)
        .map(|v| v.cloned().collect())
        .unwrap_or_default();
    let initial = m.get_flag(crate::upstream::expand::options::INITIAL);

    // The tab stops and any `--help`/`--version`, replayed in glibc's order (see
    // `upstream::expand::option_events` for why this is not read from `ArgMatches`): each
    // occurrence of `-t`/`--tabs`/`-N` appends to one list, an invalid value ends the
    // program where it is met, and `--help`/`--version` prints and exits where it is met.
    let mut stops = TabStops::default();
    let mut display = None;
    let mut tab_error: Vec<String> = Vec::new();
    for ev in option_events(&ctx.args) {
        match ev {
            Event::Tabs(list) => {
                if let Err(msgs) = stops.parse_list(&list) {
                    tab_error = msgs;
                    break;
                }
            }
            Event::Display(help) => {
                // Never reached on a cut: the core's option check stops at a
                // `--help`/`--version` and reports no getopt error after it, so
                // `ctx.args` with `options_cut` holds no `--help`. The `Ok` this leads to
                // is dropped by the core either way.
                display = Some(if help {
                    Display::Help
                } else {
                    Display::Version
                });
                break;
            }
        }
    }

    if !tab_error.is_empty() {
        if ctx.options_cut {
            // api-0.80 (04 §2, "Value errors before a later getopt error"): the core's
            // option check failed on an argument *after* these, and `expand.c` refuses the
            // tab list *inside* its option loop — `case 't':` and the digit cases pass
            // `optarg` to `parse_tab_stops`, which prints with `error (0, 0, …)` and then
            // `expand-common.c`'s caller reaches `exit (EXIT_FAILURE)`. So GNU prints these
            // messages and nothing else: exit 1, no `Try 'expand --help'` line, nothing
            // read. `UsageError::fatal` carries both the message and the status; the
            // checks `main` makes after the loop are skipped, as they are in GNU.
            //
            // `chain` answers `None` for an empty iterator, which the `is_empty` check
            // above rules out; the `if let` keeps the answer out of a panic (04 §7), the
            // shape `applets/nl/src/args.rs::chain_with` uses. Were it ever `None`, the
            // `Ok` below carries the same messages to `run`, which prints them.
            if let Some(e) = UsageError::chain(
                tab_error
                    .iter()
                    .map(|msg| UsageError::fatal(msg.clone(), 1)),
            ) {
                return Err(e);
            }
        }
        return Ok(ExpandArgs {
            initial,
            stops,
            operands,
            display,
            tab_error,
        });
    }

    if ctx.options_cut {
        // Everything left for getopt includes an error, so `main` never reaches the calls
        // below; the core prints its own getopt error and this answer is dropped. The
        // parse itself still happened, which is what keeps `-t 8 nope -Q` from reporting
        // anything about `nope` (golden `expand-order-post-loop-operand`).
        return Ok(ExpandArgs {
            initial,
            stops,
            operands,
            display,
            tab_error,
        });
    }

    // `finalize_tab_stops` + `validate_tab_stops` (expand-common.c), which `main` calls
    // after the loop and before opening any input: a stop of 0, a list that does not
    // ascend, `/N` together with `+N`, and the tab columns too far apart.
    if let Some(msg) = stops.validate() {
        tab_error.push(msg);
    }
    Ok(ExpandArgs {
        initial,
        stops,
        operands,
        display,
        tab_error,
    })
}

/// The text of `expand --help` (stdout, exit 0): clap's rendering of `command()`, whose
/// usage line and option rows follow GNU's. G11 checks that every in-scope option,
/// including the obsolete `-4` spelling, appears here.
pub fn help_text() -> String {
    command().render_help().to_string()
}

/// The text of `expand --version` (stdout, exit 0). GNU prints its package and copyright;
/// gvnix names itself, as the `fold`, `seq` and `dirname` applets do (08 §2).
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Expand as gvnix_applet_api::AppletImpl>::META)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::getopt::OptTable;

    /// What the core does (`registry.rs`, with `OPTIONS_IN_ORDER`): the glibc-style option
    /// check, then `parse` on the arguments before the option it failed on, then whichever
    /// of the two errors came first — the applet's, or getopt's with its Try line.
    fn core_parse(argv: &[&str]) -> Result<ExpandArgs, UsageError> {
        let cmd = command();
        let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
        let (args, cut, getopt): (Vec<OsString>, bool, Option<String>) =
            match OptTable::new(&cmd).check_at(&raw) {
                Ok(_) => (raw, false, None),
                Err((at, message)) => (raw[..at].to_vec(), true, Some(message)),
            };
        let given = OptTable::new(&cmd).inline_optional_shorts(&args, OBS_LETTERS);
        let m = cmd
            .try_get_matches_from(std::iter::once("expand".into()).chain(given))
            .map_err(|e| UsageError::new(first_line(&e)))?;
        let ctx = ParseCtx {
            prog: "expand".into(),
            args,
            options_cut: cut,
            ..Default::default()
        };
        match parse(&m, &ctx) {
            Ok(x) => match getopt {
                Some(message) => Err(UsageError::new(message)),
                None => Ok(x),
            },
            Err(e) => Err(e),
        }
    }

    fn first_line(e: &clap::Error) -> String {
        let s = e.render().to_string();
        let l = s.lines().next().unwrap_or("").trim();
        l.strip_prefix("error: ").unwrap_or(l).to_string()
    }

    fn a(argv: &[&str]) -> ExpandArgs {
        core_parse(argv).expect("parses")
    }

    /// The tab-stop state as `run` would hand it to the expander.
    fn stops_of(argv: &[&str]) -> TabStops {
        a(argv).stops.finish()
    }

    fn err_of(argv: &[&str]) -> Vec<String> {
        a(argv).tab_error
    }

    #[test]
    fn no_arguments_means_stdin_and_a_tab_every_8_columns() {
        let x = a(&[]);
        assert!(!x.initial);
        assert!(x.operands.is_empty());
        assert!(x.tab_error.is_empty());
        assert_eq!(x.display, None);
        let s = stops_of(&[]);
        assert_eq!(
            (s.tab_size, s.stops.as_slice(), s.extend, s.increment),
            (8, [].as_slice(), 0, 0)
        );
    }

    #[test]
    fn every_in_scope_flag_in_every_spelling() {
        for f in ["-i", "--initial"] {
            assert!(a(&[f]).initial, "{f}");
        }
        for f in ["-t", "--tabs"] {
            assert_eq!(stops_of(&[f, "4"]).tab_size, 4, "{f}");
        }
        // attached and `=` forms, and glibc's unique-prefix abbreviations
        assert_eq!(stops_of(&["-t4"]).tab_size, 4);
        assert_eq!(stops_of(&["--tabs=6"]).tab_size, 6);
        assert_eq!(stops_of(&["--tab", "6"]).tab_size, 6);
        assert_eq!(stops_of(&["--t", "6"]).tab_size, 6);
        assert!(a(&["--ini"]).initial);
        // options after an operand are permuted, as glibc does
        let y = a(&["a.txt", "-i"]);
        assert!(y.initial);
        assert_eq!(y.operands, [OsString::from("a.txt")]);
        assert_eq!(
            a(&["-i", "a.txt", "-"]).operands,
            [OsString::from("a.txt"), OsString::from("-")]
        );
    }

    #[test]
    fn a_second_tabs_adds_to_the_list_rather_than_replacing_it() {
        // Measured against the reference: `expand -t 4 -t 8` indents to 4 and then to 8.
        assert_eq!(stops_of(&["-t", "4", "-t", "8"]).stops, [4, 8]);
        assert_eq!(stops_of(&["-t", "4,8", "-t", "12"]).stops, [4, 8, 12]);
        // and the reference refuses a list that does not ascend across occurrences
        for argv in [
            vec!["-t", "8", "-t", "4"],
            vec!["-t", "4", "-t", "4"],
            vec!["-4", "-t", "4"],
        ] {
            assert_eq!(
                err_of(&argv),
                ["tab sizes must be ascending".to_string()],
                "{argv:?}"
            );
        }
        // The `/N` and `+N` of one occurrence survive a later occurrence, as they do in
        // GNU, where they are globals set by `parse_tab_stops`.
        let s = stops_of(&["-t", "3,/4", "-t", "9"]);
        assert_eq!((s.stops.as_slice(), s.extend), ([3, 9].as_slice(), 4));
    }

    #[test]
    fn the_obsolete_number_is_taken_from_the_arguments_like_glibc() {
        assert_eq!(stops_of(&["-4"]).tab_size, 4);
        assert_eq!(stops_of(&["-40"]).tab_size, 40);
        // `-i4`: the cluster ends at the digit, whose value is the rest of the token
        let x = a(&["-i4"]);
        assert!(x.initial);
        assert_eq!(stops_of(&["-i4"]).tab_size, 4);
        // `-4,8` is one obsolete form: the comma is a list separator
        assert_eq!(stops_of(&["-4,8"]).stops, [4, 8]);
        // after `--` a numeric token is a file name
        let y = a(&["--", "-4"]);
        assert_eq!(y.operands, [OsString::from("-4")]);
        assert_eq!(stops_of(&["--", "-4"]).tab_size, 8);
        // and `--` itself is not an operand
        assert!(a(&["--"]).operands.is_empty());
    }

    #[test]
    fn a_single_number_is_a_repeat_distance_and_a_list_is_a_list() {
        // `finalize_tab_stops`: one explicit stop and no specifier means the repeat
        // distance; two or more mean the list.
        assert_eq!(stops_of(&["-t", "3"]).tab_size, 3);
        assert_eq!(stops_of(&["-t", "3,7"]).stops, [3, 7]);
        assert_eq!(stops_of(&["-t", "3,7"]).tab_size, 0);
        // blanks separate as well as commas; an empty field is no stop at all
        assert_eq!(stops_of(&["-t", "2 5"]).stops, [2, 5]);
        assert_eq!(stops_of(&["-t", ",5,"]).stops, [5]);
        assert_eq!(stops_of(&["-t", "5,,3"]).stops, [5, 3]); // refused, see below
        // a lone specifier is the repeat distance (`expand -t /3` indents to multiples of 3)
        assert_eq!(stops_of(&["-t", "/3"]).tab_size, 3);
        // a specifier with no number behind it sets nothing
        assert_eq!(stops_of(&["-t", "4,+/"]).tab_size, 4);
    }

    #[test]
    fn value_errors_are_the_references_words() {
        // Each of these strings is what the pinned reference prints, quote and all.
        assert_eq!(
            err_of(&["-t", "x"]),
            ["tab size contains invalid character(s): ‘x’".to_string()]
        );
        // quoted from the offending byte to the end of the argument
        assert_eq!(
            err_of(&["-t", "1,5x,9"]),
            ["tab size contains invalid character(s): ‘x,9’".to_string()]
        );
        // the too-large run is quoted alone, and the scan goes on after it
        assert_eq!(
            err_of(&["-t", "2,99999999999999999999,4"]),
            ["tab stop is too large ‘99999999999999999999’".to_string()]
        );
        assert_eq!(
            err_of(&["-t", "99999999999999999999x"]),
            [
                "tab stop is too large ‘99999999999999999999’".to_string(),
                "tab size contains invalid character(s): ‘x’".to_string(),
            ]
        );
        // two messages from one argument, each quoted from its own byte
        assert_eq!(
            err_of(&["-t", "5/6/7"]),
            [
                "'/' specifier not at start of number: ‘/6/7’".to_string(),
                "'/' specifier not at start of number: ‘/7’".to_string(),
            ]
        );
        assert_eq!(
            err_of(&["-t", "5+3"]),
            ["'+' specifier not at start of number: ‘+3’".to_string()]
        );
        assert_eq!(
            err_of(&["-t", "5,+3,+2"]),
            ["'+' specifier only allowed with the last value".to_string()]
        );
        assert_eq!(
            err_of(&["-t", "5,/3,10"]),
            ["'/' specifier only allowed with the last value".to_string()]
        );
        assert_eq!(
            err_of(&["-4x"]),
            ["tab size contains invalid character(s): ‘x’".to_string()]
        );
        // a token taken as the value of `-t` is not an option
        assert_eq!(
            err_of(&["-t", "-4"]),
            ["tab size contains invalid character(s): ‘-4’".to_string()]
        );
        assert_eq!(
            err_of(&["-t", "--help"]),
            ["tab size contains invalid character(s): ‘--help’".to_string()]
        );
    }

    #[test]
    fn the_checks_after_the_loop_are_the_references_too() {
        assert_eq!(err_of(&["-t", "0"]), ["tab size cannot be 0".to_string()]);
        assert_eq!(err_of(&["-t", "0,0"]), ["tab size cannot be 0".to_string()]);
        assert_eq!(err_of(&["-t", "5,0"]), ["tab size cannot be 0".to_string()]);
        assert_eq!(
            err_of(&["-t", "5,,3"]),
            ["tab sizes must be ascending".to_string()]
        );
        assert_eq!(
            err_of(&["-t", "1,/2", "-t", "+3"]),
            ["'/' specifier is mutually exclusive with '+'".to_string()]
        );
        // an empty list is not an error: it leaves the default of 8
        assert_eq!(err_of(&["-t", ""]), Vec::<String>::new());
        assert_eq!(stops_of(&["-t", ""]).tab_size, 8);
        // and the check runs before any input is read: `-t 0 nope` reports the 0 only
        assert_eq!(
            err_of(&["-t", "0", "nope"]),
            ["tab size cannot be 0".to_string()]
        );
        // a blank is a separator in the C locale, so `5 3` is a list of two and `3` alone
        // is an operand: `expand -t 5 3` complains about the file, not the list (measured)
        assert_eq!(stops_of(&["-t", "5", "3"]).tab_size, 5);
        assert_eq!(err_of(&["-t", "5", "3"]), Vec::<String>::new());
    }

    #[test]
    fn help_and_version_are_decided_in_argv_order() {
        assert_eq!(a(&["--help"]).display, Some(Display::Help));
        assert_eq!(a(&["--ver"]).display, Some(Display::Version));
        assert_eq!(a(&["-t", "x", "--help"]).display, None);
        assert_eq!(a(&["-t", "x", "--help"]).tab_error.len(), 1);
        assert_eq!(a(&["--help", "-t", "x"]).display, Some(Display::Help));
        assert!(a(&["--help", "-t", "x"]).tab_error.is_empty());
        // a valid list before it changes nothing
        assert_eq!(a(&["-t", "4", "--version"]).display, Some(Display::Version));
    }

    #[test]
    fn options_gnu_does_not_have_are_refused() {
        // `-U`/`--no-utf8` is upstream's extension (card §3), `-h`/`-V` are not GNU's. The
        // text is glibc's, which the core produces from the same option table; the messages
        // are the ones the pinned reference prints (measured).
        for (bad, want) in [
            ("-U", "invalid option -- 'U'"),
            ("--no-utf8", "unrecognized option '--no-utf8'"),
            ("-h", "invalid option -- 'h'"),
            ("-V", "invalid option -- 'V'"),
            ("-x", "invalid option -- 'x'"),
            (
                "--definitely-invalid",
                "unrecognized option '--definitely-invalid'",
            ),
        ] {
            let e = core_parse(&[bad]).expect_err("{bad} must be refused");
            assert_eq!(e.message, want, "{bad}");
            assert!(e.hint, "{bad}: a getopt error carries the Try line");
        }
        // `--` ends the options, so a numeric token after it is a file name and the
        // obsolete form never happens (golden `expand-operand-named-dashdash-number`).
        let x = core_parse(&["--", "-4"]).expect("operands are not options");
        assert_eq!(x.operands, [OsString::from("-4")]);
    }

    // --- api-0.80: `OPTIONS_IN_ORDER` (04 §2, "Value errors before a later getopt error")

    #[test]
    fn an_in_loop_value_error_is_reported_before_a_later_getopt_error() {
        for (argv, want) in [
            (
                vec!["-t", "x", "-Q"],
                "tab size contains invalid character(s): ‘x’",
            ),
            (
                vec!["-t", "x", "-t"],
                "tab size contains invalid character(s): ‘x’",
            ),
            (
                vec!["--tabs=x", "--bogus"],
                "tab size contains invalid character(s): ‘x’",
            ),
            (
                vec!["f.txt", "-t", "5x", "-Q"],
                "tab size contains invalid character(s): ‘x’",
            ),
            (
                vec!["-4x", "-Q"],
                "tab size contains invalid character(s): ‘x’",
            ),
        ] {
            let e = core_parse(&argv).expect_err("returned, not carried");
            assert_eq!(e.message, want, "{argv:?}");
            assert_eq!(
                e.code,
                Some(1),
                "{argv:?}: `exit (EXIT_FAILURE)` from the loop"
            );
            assert!(!e.hint, "{argv:?}: a refused tab list prints no Try line");
        }
    }

    #[test]
    fn without_a_cut_the_same_error_is_carried_to_run() {
        // No getopt error anywhere, so nothing is cut: the refusal is printed by `run` as
        // an error record, which is what keeps the no-`Try`-line shape of the
        // `expand-bad-list` and `expand-tab-zero` goldens.
        for (argv, want) in [
            (
                vec!["-t", "x"],
                "tab size contains invalid character(s): ‘x’",
            ),
            (vec!["-t", "0"], "tab size cannot be 0"),
            (vec!["f.txt", "-t", "0"], "tab size cannot be 0"),
        ] {
            let x = core_parse(&argv).expect("no getopt error, so no cut");
            assert_eq!(x.tab_error, [want.to_string()], "{argv:?}");
        }
    }

    #[test]
    fn a_cut_skips_only_the_checks_after_the_loop() {
        // `-t 5 nope -Q`: the reference prints `invalid option -- 'Q'` and never opens
        // `nope` (measured; golden `expand-order-post-loop-operand`). The tab list before
        // the cut is still parsed, and only `validate_tab_stops` is skipped.
        for (argv, stops, size) in [
            (vec!["-t", "5", "nope", "-Q"], [5].as_slice(), 5),
            (vec!["-t", "0", "-Q"], [0].as_slice(), 0),
        ] {
            let e = core_parse(&argv).expect_err("getopt's error is the one printed");
            assert_eq!(e.message, "invalid option -- 'Q'", "{argv:?}");
            assert!(
                e.earlier.is_empty(),
                "{argv:?}: nothing was refused in the loop"
            );
            assert!(e.hint, "{argv:?}: glibc's error carries the Try line");
            // what `parse` made of the arguments before the fault: the list is recorded,
            // and the check that would refuse `0` (`tab size cannot be 0`) never ran
            let x = core_parse_prefix(&argv).expect("the cut parses");
            assert!(x.tab_error.is_empty(), "{argv:?}");
            assert_eq!(x.stops.finish().stops, stops, "{argv:?}");
            assert_eq!(x.stops.finish().tab_size, size, "{argv:?}");
        }
        // `-Q` first cuts to nothing, so the applet reports nothing of its own and getopt's
        // error stands alone (`-t x` behind it is never reached).
        for argv in [vec!["-Q", "-t", "x"], vec!["-Q", "-4x"]] {
            let e = core_parse(&argv).expect_err("getopt's error is the one printed");
            assert_eq!(e.message, "invalid option -- 'Q'", "{argv:?}");
            assert!(e.earlier.is_empty(), "{argv:?}");
        }
    }

    /// `parse` on the arguments the option check stopped before, as the core calls it.
    fn core_parse_prefix(argv: &[&str]) -> Result<ExpandArgs, UsageError> {
        let cmd = command();
        let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
        let at = match OptTable::new(&cmd).check_at(&raw) {
            Ok(n) => n,
            Err((at, _)) => at,
        };
        let args = raw[..at].to_vec();
        let given = OptTable::new(&cmd).inline_optional_shorts(&args, OBS_LETTERS);
        let m = cmd
            .try_get_matches_from(std::iter::once("expand".into()).chain(given))
            .map_err(|e| UsageError::new(first_line(&e)))?;
        parse(
            &m,
            &ParseCtx {
                prog: "expand".into(),
                args,
                options_cut: at < raw.len(),
                ..Default::default()
            },
        )
    }

    #[test]
    fn the_help_lists_every_in_scope_option_and_neither_short_flag() {
        // clap renders a value option as `--tabs <LIST>` where GNU writes
        // `--tabs=LIST`; the text is ours either way (08 §2), so this checks that every
        // in-scope option is offered and that the flags GNU does not have are not.
        let help = help_text();
        for f in [
            "-i, --initial",
            "-t, --tabs",
            "--help",
            "--version",
            "[FILE]",
            "-4",
        ] {
            assert!(help.contains(f), "{f} missing from --help:\n{help}");
        }
        for f in ["-h, --help", "-V, --version", "-U", "--no-utf8"] {
            assert!(!help.contains(f), "{f} is not expand's option:\n{help}");
        }
        assert!(
            version_text().starts_with("expand (gvnix, GNU coreutils compatible) 9.4\n"),
            "{}",
            version_text()
        );
    }

    #[test]
    fn help_and_version_read_no_input() {
        let r = gvnix_applet_api::testing::run::<crate::Expand>(&["--help"], b"a\tb\n");
        assert_eq!(r.code, 0, "--help");
        let out = String::from_utf8_lossy(&r.stdout).into_owned();
        assert!(out.contains("Usage: expand [OPTION]... [FILE]..."), "{out}");
        assert!(!out.contains("a\tb"), "the input was read: {out}");
        assert!(
            r.stderr.is_empty(),
            "--help wrote to stderr: {:?}",
            r.stderr
        );

        let r = gvnix_applet_api::testing::run::<crate::Expand>(&["--version"], b"a\tb\n");
        assert_eq!(r.code, 0, "--version");

        for (f, ch) in [("-h", "h"), ("-V", "V"), ("-U", "U")] {
            let r = gvnix_applet_api::testing::run::<crate::Expand>(&[f], b"");
            assert_eq!(r.code, 1, "{f}");
            assert_eq!(
                String::from_utf8_lossy(&r.stderr).into_owned(),
                format!(
                    "expand: invalid option -- '{ch}'\nTry 'expand --help' for more information.\n"
                ),
                "{f}"
            );
        }
    }
}
