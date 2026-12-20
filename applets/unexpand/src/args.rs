use crate::upstream::unexpand::{Event, TabStops, option_events};
use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2, `docs/applets/unexpand.md`), declared from upstream's
// `uu_app()` in `src/uu/unexpand/src/unexpand.rs`. Three rows of the card are GNU's and
// not upstream's, and the three departures are recorded in `UPSTREAM.md`:
//
// - `--first-only` has NO short form. GNU's optstring is `",0123456789at:"`: `-f` is
//   `unexpand: invalid option -- 'f'` in the reference (upstream gives the long option a
//   `-f`, and expands the obsolete `-N` to `--tabs=N --first-only`). Measured with
//   `cargo xtask gnu-run unexpand -- -f`.
// - The obsolete `-<N>` form is declared as the ten digit shorts plus `,`, one token per
//   digit, because GNU's `case '0' … '9':` has no `:` after it in the optstring: `-40` is
//   TWO option characters accumulated by `main` into one number, and `-4,8` is `4`, `,`
//   and `8`. `applets/expand`'s optstring spells the digits `N::` (optional attached
//   value), which is why its declaration differs (see its `args.rs`).
// - `-t` does NOT override itself across occurrences: GNU's `parse_tab_stops` appends to
//   one list kept for the whole invocation, so `unexpand -t 4 -t 8` uses the stops 4 and
//   8 while `unexpand -t 8 -t 4` is `tab sizes must be ascending`. Both `-t` occurrences
//   reach `parse` through `option_events`, not through `ArgMatches`.
//
// `-U`/`--no-utf8` is NOT declared: GNU coreutils 9.4 has no such option, and the card
// puts upstream's codeset handling out of scope (§3). `-h`/`-V` are not declared either —
// `unexpand -h` is `invalid option -- 'h'` in the reference — so `--help`/`--version` are
// long-only, the pattern fold/seq/uname/basename use (04 §2).

/// 04 §2: the core treats a `SetTrue` flag with one of these ids as glibc's
/// `--help`/`--version` (it ends option processing), which is what lets `command()`
/// disable clap's automatic `-h`/`-V`.
pub const HELP: &str = "help";
pub const VERSION: &str = "version";

/// Ids for the ten obsolete `-NUM` option characters (see `command`).
const OBS_IDS: [&str; 10] = [
    "obs-0", "obs-1", "obs-2", "obs-3", "obs-4", "obs-5", "obs-6", "obs-7", "obs-8", "obs-9",
];

/// Id for the obsolete `,` option character, which commits the accumulated obsolete
/// number as a tab stop (`case ','` in `unexpand.c`).
const OBS_COMMA: &str = "obs-comma";

/// What the invocation asked for instead of converting anything. glibc prints from inside
/// the option loop and `exit`s, so it wins over anything after it and loses only to a tab
/// value it died on before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

#[derive(Clone, Debug)]
pub struct UnexpandArgs {
    /// `-a`: convert every run of blanks that reaches a tab stop, not only the leading one.
    pub all: bool,
    /// `--first-only`: convert only the leading blanks; overrides `-a` and `-t`'s
    /// implication of `-a` (GNU's `convert_first_only`, applied after the option loop).
    pub first_only: bool,
    /// Whether a `-t`/`--tabs` occurred at all: GNU's `case 't':` sets
    /// `convert_entire_line` the way `-a` does, so `-t 4` alone converts every run.
    pub saw_tabs: bool,
    /// What GNU's option loop accumulated: the explicit stops, the `/N` (`extend`) and
    /// `+N` (`increment`) values, and nothing else — the repeat distance is derived by
    /// `TabStops::finish`, the counterpart of `finalize_tab_stops`.
    pub stops: TabStops,
    pub operands: Vec<OsString>,
    /// `--help`/`--version` requested: print and exit 0, without looking at the operands.
    pub display: Option<Display>,
    /// What the reference printed before it `exit (EXIT_FAILURE)`s: the fatal message(s)
    /// of the option loop (`tab stop value is too large`, a refused list) or of
    /// `validate_tab_stops` after it (never both — the first ends the program). Reported
    /// by `run` as error records with exit 1, because GNU's messages carry no
    /// `Try 'unexpand --help'` line, which the core adds to a plain `UsageError`. Empty in
    /// the normal case. With `ctx.options_cut` (api-0.80) the same messages come back
    /// from `parse` as `UsageError::fatal`s — see `parse` and NOTES.md.
    pub tab_error: Vec<String>,
}

// upstream: src/uu/unexpand/src/unexpand.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`uu_app`), adapted as marked and recorded in UPSTREAM.md.
pub fn command() -> clap::Command {
    clap::Command::new("unexpand") // [adapted: `uucore::util_name()` -> the applet name]
        .about("Convert blanks in each FILE to tabs, writing to standard output.") // [adapted: translate!("unexpand-about") -> English, GNU's own line from `usage ()`]
        .override_usage("unexpand [OPTION]... [FILE]...") // [adapted: `format_usage(translate!("unexpand-usage"))` -> GNU's usage line]
        // [adapted: upstream leaves clap's automatic `-h`/`-V`. GNU's unexpand has only
        // the two long options (`unexpand -h` -> `invalid option -- 'h'`), so they are
        // disabled here and declared long-only below.]
        .disable_help_flag(true)
        .disable_version_flag(true)
        // [added: GNU's help prints the tab-list grammar (`emit_tab_list_info`) after the
        // option rows; clap's template has no place for it, so it goes here, together
        // with what `-t` implies about `-a` and with the obsolete `-N` spelling, which is
        // part of this applet's interface (card §2) and which GNU's own help does not
        // mention.]
        .help_template("{about}\n\nUsage: {usage}\n\nOptions:\n{options}\n\nWith no FILE, or when FILE is -, read standard input.\n\n-t also enables -a: every run of blanks that reaches a tab stop is\nconverted, not only the leading one. The last item of a LIST may be prefixed\nwith '/' to give the tab size to use after the last explicitly specified tab\nstop, or with '+' to align the remaining tab stops relative to that stop\ninstead of column 0. A LIST item may be separated by a comma or by blanks;\nthe stops must ascend.\nA -N (for example -3) is the obsolete spelling of -t N; unlike -t it does\nnot enable -a.")
        .infer_long_args(true)
        // [adapted: getopt tolerates a repeated option; for unexpand it is not an override
        // but an append (see the note at the top of this file), which `option_events`
        // implements on the raw arguments. For clap this only keeps `-t 4 -t 8` from being
        // reported as a duplicate.]
        .args_override_self(true)
        .arg(
            Arg::new(crate::upstream::unexpand::options::ALL)
                .short('a')
                .long("all")
                .help("convert all blanks, instead of just initial blanks") // [adapted: GNU's row, not upstream's]
                .action(ArgAction::SetTrue),
        )
        .arg(
            // [adapted: upstream gives this option the short `-f`; GNU has no `-f`
            // (measured: `invalid option -- 'f'`), so there is no `.short(..)` here.]
            Arg::new(crate::upstream::unexpand::options::FIRST_ONLY)
                .long("first-only")
                .help("convert only leading sequences of blanks (overrides -a)")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(crate::upstream::unexpand::options::TABS)
                .short('t')
                .long("tabs")
                .value_name("LIST")
                .help("have tabs N characters apart instead of 8, or use a comma separated list of TAB positions (enables -a)") // [adapted: GNU's two `-t` rows merged]
                // A token taken as the value of `-t` is an argument, never an option:
                // `unexpand -t -4` is the tab list `-4`, and `unexpand -t --help` is the
                // tab list `--help`, not the help (both measured against the reference).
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
            Arg::new(crate::upstream::unexpand::options::FILE)
                .hide(true)
                .action(ArgAction::Append)
                .value_parser(value_parser!(OsString)), // [adapted: paths are bytes]
        )
        // [added: GNU's obsolete `-NUM` form — the optstring ",0123456789at:" makes every
        // digit a valueless option character that `main` accumulates into one number
        // (`unexpand.c`'s `case '0' … '9':`). Declared as valueless flags, one clap arg
        // per digit, so the core's glibc-style check accepts `-40` and `-4,8` as clusters
        // of declared characters; the digits and the `,` are replayed from the raw
        // arguments in `parse` (see `upstream::unexpand::option_events`).]
        .args(OBS_IDS.iter().zip(b'0'..=b'9').map(|(id, d)| {
            Arg::new(*id)
                .short(d as char)
                .num_args(0)
                .action(ArgAction::SetTrue)
                .hide(true)
        }))
        .arg(
            Arg::new(OBS_COMMA)
                .short(',')
                .num_args(0)
                .action(ArgAction::SetTrue)
                .hide(true),
        )
}

pub fn parse(m: &clap::ArgMatches, ctx: &ParseCtx) -> Result<UnexpandArgs, UsageError> {
    let operands: Vec<OsString> = m
        .get_many::<OsString>(crate::upstream::unexpand::options::FILE)
        .map(|v| v.cloned().collect())
        .unwrap_or_default();
    let all = m.get_flag(crate::upstream::unexpand::options::ALL);
    let first_only = m.get_flag(crate::upstream::unexpand::options::FIRST_ONLY);

    // The tab stops and any `--help`/`--version`, replayed in glibc's order (see
    // `upstream::unexpand::option_events` for why this is not read from `ArgMatches`):
    // each `-t`/`--tabs` occurrence appends to one list, each digit character accumulates
    // into GNU's `tabval`, `,` commits it, an invalid value ends the program where it is
    // met, and `--help`/`--version` prints and exits where it is met.
    let mut stops = TabStops::default();
    let mut saw_tabs = false;
    let mut display = None;
    let mut tab_error: Vec<String> = Vec::new();
    // GNU's own accumulator for the obsolete form (`unexpand.c`'s `main`).
    let mut tabval = 0u64;
    let mut have_tabval = false;
    for ev in option_events(&ctx.args) {
        match ev {
            Event::Tabs(list) => {
                // `case 't':` sets `convert_entire_line` — `-t` implies `-a` — and passes
                // its argument to `parse_tab_stops`, which dies inside the loop on a bad
                // list.
                saw_tabs = true;
                if let Err(msgs) = stops.parse_list(&list) {
                    tab_error = msgs;
                    break;
                }
            }
            Event::Digit(d) => {
                if !have_tabval {
                    tabval = 0;
                    have_tabval = true;
                }
                // `DECIMAL_DIGIT_ACCUMULATE (tabval, c - '0', uintmax_t)`
                match tabval
                    .checked_mul(10)
                    .and_then(|v| v.checked_add(u64::from(d - b'0')))
                {
                    Some(v) => tabval = v,
                    None => {
                        // GNU dies here with the unquoted message — the other "too large"
                        // one (`parse_tab_stops`) quotes the number, this one does not
                        // (measured: `unexpand -99999999999999999999`).
                        tab_error = vec!["tab stop value is too large".to_string()];
                        break;
                    }
                }
            }
            Event::Comma => {
                if have_tabval {
                    stops.add(tabval);
                }
                have_tabval = false;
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
            // option check failed on an argument *after* these, and `unexpand.c` refuses
            // the tab value *inside* its option loop — the digit cases call
            // `error (EXIT_FAILURE, 0, _("tab stop value is too large"))`, and
            // `case 't':` passes `optarg` to `parse_tab_stops`, which prints with
            // `error (0, 0, …)` and then its caller reaches `exit (EXIT_FAILURE)`. So GNU
            // prints these messages and nothing else: exit 1, no `Try 'unexpand --help'`
            // line, nothing read. `UsageError::fatal` carries both the message and the
            // status; the checks `main` makes after the loop are skipped, as they are in
            // GNU.
            //
            // `chain` answers `None` for an empty iterator, which the `is_empty` check
            // above rules out; the `if let` keeps the answer out of a panic (04 §7), the
            // shape `applets/expand/src/args.rs` uses. Were it ever `None`, the `Ok` below
            // carries the same messages to `run`, which prints them.
            if let Some(e) = UsageError::chain(
                tab_error
                    .iter()
                    .map(|msg| UsageError::fatal(msg.clone(), 1)),
            ) {
                return Err(e);
            }
        }
        return Ok(UnexpandArgs {
            all,
            first_only,
            saw_tabs,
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
        // anything about `nope` (golden `unexpand-order-post-loop-operand`).
        return Ok(UnexpandArgs {
            all,
            first_only,
            saw_tabs,
            stops,
            operands,
            display,
            tab_error,
        });
    }

    // `main` after the loop, in its order: `if (convert_first_only) convert_entire_line
    // = false;` (recorded by `run` from the two flags), `if (have_tabval) add_tab_stop
    // (tabval);`, then `finalize_tab_stops ()`, which is where `validate_tab_stops` runs:
    // a stop of 0, a list that does not ascend, `/N` together with `+N`. The obsolete
    // number lands *after* whatever `-t` already collected, so `unexpand -3 -t 4` is the
    // list `4, 3` and is refused (measured).
    if have_tabval {
        stops.add(tabval);
    }
    if let Some(msg) = stops.validate() {
        tab_error.push(msg);
    }
    Ok(UnexpandArgs {
        all,
        first_only,
        saw_tabs,
        stops,
        operands,
        display,
        tab_error,
    })
}

/// The text of `unexpand --help` (stdout, exit 0): clap's rendering of `command()`, whose
/// usage line and option rows follow GNU's. G11 checks that every in-scope option,
/// including the obsolete `-3` spelling, appears here.
pub fn help_text() -> String {
    command().render_help().to_string()
}

/// The text of `unexpand --version` (stdout, exit 0). GNU prints its package and
/// copyright; gvnix names itself, as the `fold`, `seq` and `dirname` applets do (08 §2).
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Unexpand as gvnix_applet_api::AppletImpl>::META)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::getopt::OptTable;

    /// What the core does (`registry.rs`, with `OPTIONS_IN_ORDER`): the glibc-style option
    /// check, then `parse` on the arguments before the option it failed on, then whichever
    /// of the two errors came first — the applet's, or getopt's with its Try line.
    fn core_parse(argv: &[&str]) -> Result<UnexpandArgs, UsageError> {
        let cmd = command();
        let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
        let (args, cut, getopt): (Vec<OsString>, bool, Option<String>) =
            match OptTable::new(&cmd).check_at(&raw) {
                Ok(_) => (raw, false, None),
                Err((at, message)) => (raw[..at].to_vec(), true, Some(message)),
            };
        let m = cmd
            .try_get_matches_from(std::iter::once("unexpand".into()).chain(args.clone()))
            .map_err(|e| UsageError::new(first_line(&e)))?;
        let ctx = ParseCtx {
            prog: "unexpand".into(),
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

    fn a(argv: &[&str]) -> UnexpandArgs {
        core_parse(argv).expect("parses")
    }

    /// The tab-stop state as `run` would hand it to the unexpander.
    fn stops_of(argv: &[&str]) -> TabStops {
        a(argv).stops.finish()
    }

    fn err_of(argv: &[&str]) -> Vec<String> {
        a(argv).tab_error
    }

    #[test]
    fn no_arguments_means_stdin_and_a_tab_every_8_columns() {
        let x = a(&[]);
        assert!(!x.all);
        assert!(!x.first_only);
        assert!(!x.saw_tabs);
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
        for f in ["-a", "--all"] {
            assert!(a(&[f]).all, "{f}");
        }
        for f in ["--first-only", "--first"] {
            assert!(a(&[f]).first_only, "{f}");
        }
        for f in ["-t", "--tabs"] {
            assert_eq!(stops_of(&[f, "4"]).tab_size, 4, "{f}");
        }
        // attached and `=` forms, and glibc's unique-prefix abbreviations
        assert_eq!(stops_of(&["-t4"]).tab_size, 4);
        assert_eq!(stops_of(&["--tabs=6"]).tab_size, 6);
        assert_eq!(stops_of(&["--tab", "6"]).tab_size, 6);
        assert!(a(&["--al"]).all);
        // `-t` implies `-a`; `--first-only` cancels it again
        assert!(a(&["-t", "4"]).saw_tabs);
        assert!(a(&["--tabs=4", "-a"]).saw_tabs && a(&["--tabs=4", "-a"]).all);
        // options after an operand are permuted, as glibc does
        let y = a(&["a.txt", "-a"]);
        assert!(y.all);
        assert_eq!(y.operands, [OsString::from("a.txt")]);
        assert_eq!(
            a(&["-a", "a.txt", "-"]).operands,
            [OsString::from("a.txt"), OsString::from("-")]
        );
    }

    #[test]
    fn a_second_tabs_adds_to_the_list_rather_than_replacing_it() {
        // Measured against the reference: `unexpand -t 4 -t 8` indents to 4 and then to 8.
        assert_eq!(stops_of(&["-t", "4", "-t", "8"]).stops, [4, 8]);
        assert_eq!(stops_of(&["-t", "4,8", "-t", "12"]).stops, [4, 8, 12]);
        // and the reference refuses a list that does not ascend across occurrences —
        // including across the obsolete form, whose number is appended after the loop
        for argv in [
            vec!["-t", "8", "-t", "4"],
            vec!["-t", "4", "-t", "4"],
            vec!["-4", "-t", "4"],
            vec!["-10,3", "-t", "8"],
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
    fn the_obsolete_form_accumulates_and_commits() {
        // `-40` is one number accumulated over two option characters (measured)
        assert_eq!(stops_of(&["-40"]).tab_size, 40);
        // `-4,8` is the list 4, 8: `,` commits the accumulated value
        assert_eq!(stops_of(&["-4,8"]).stops, [4, 8]);
        // a digit run after a `,` starts a new number
        assert_eq!(stops_of(&["-4,8,12"]).stops, [4, 8, 12]);
        // `-a4` and `-at4` scan past the `a`
        assert_eq!(stops_of(&["-a4"]).tab_size, 4);
        assert_eq!(stops_of(&["-at4"]).tab_size, 4);
        // a value that overflows `uintmax_t` dies with the unquoted message
        assert_eq!(
            err_of(&["-99999999999999999999"]),
            ["tab stop value is too large".to_string()]
        );
        // `-0` parses; it is the check after the loop that refuses it
        assert_eq!(err_of(&["-0"]), ["tab size cannot be 0".to_string()]);
    }

    #[test]
    fn help_and_version_win_their_place_in_the_argv() {
        assert_eq!(a(&["--help"]).display, Some(Display::Help));
        assert_eq!(a(&["--version"]).display, Some(Display::Version));
        // `--help` ends the loop: the `-t 8` after it is never read
        let x = a(&["-t", "4", "--help", "-t", "8"]);
        assert_eq!(x.display, Some(Display::Help));
        // the `-t 4` before the help was read and parsed; the `-t 8` after it never was
        assert_eq!(x.stops.stops, [4u64]);
        // …but a `-t` value it dies on before that still wins
        assert_eq!(
            err_of(&["-t", "x", "--help"]),
            ["tab size contains invalid character(s): ‘x’".to_string()]
        );
        assert_eq!(a(&["-t", "x", "--help"]).display, None);
    }

    #[test]
    fn an_unknown_option_is_getterrs_error_not_ours() {
        // `unexpand -f` and `-Q`: the core's glibc wording with the Try line (measured)
        let e = core_parse(&["-f"]).expect_err("-f");
        assert!(e.message.contains("invalid option"), "{}", e.message);
        // an invalid option after a good `-t` still reports only the option, with the Try
        // line (the `-t` was read, and nothing about it is an error)
        let e = core_parse(&["-t", "4", "-Q"]).expect_err("-Q");
        assert!(e.message.contains("invalid option"), "{}", e.message);
        // …but a tab value the loop dies on BEFORE the invalid option wins: GNU's loop
        // exits at `-t x` and never reads `-Q` (api-0.80, 04 §2)
        let e = core_parse(&["-t", "x", "-Q"]).expect_err("x");
        assert_eq!(e.message, "tab size contains invalid character(s): ‘x’");
        // a `--` ends the options: `-t` after it is a file name
        let x = a(&["--", "-t"]);
        assert_eq!(x.operands, [OsString::from("-t")]);
    }

    #[test]
    fn help_text_lists_every_in_scope_option() {
        let h = help_text();
        for needle in [
            "-a, --all",
            "--first-only",
            "-t, --tabs",
            "--help",
            "--version",
            "-3",
        ] {
            assert!(h.contains(needle), "{needle} missing from help");
        }
        // the version text names the applet and the reference (08 §2)
        let v = version_text();
        assert!(v.starts_with("unexpand (gvnix, GNU coreutils compatible) 9.4\n"));
        assert!(v.contains("GNU coreutils 9.4"));
    }
}
