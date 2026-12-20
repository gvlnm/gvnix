use crate::upstream::fold::options;
use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2), from upstream `uu_app()`:
//   -b, --bytes — count bytes instead of columns
//   -s, --spaces — break at spaces
//   -w, --width=WIDTH — width (default 80)
//   -WIDTH (obsolete) — declared as the ten digit flags so the core's option check and
//       clap accept them; `parse` takes the width text from the arguments as
//       `getopt_long`'s optional digit arguments produce it (upstream's `handle_obsolete`,
//       adapted in src/upstream/fold.rs).
// `-c/--characters` is NOT declared: GNU coreutils 9.4 has no `-c` —
// `fold -c` is `invalid option -- 'c'` and `fold --characters` is
// `unrecognized option '--characters'` (measured with `cargo xtask gnu-run`), which is what
// the core prints for an undeclared option. uutils' extension is out of scope here, as
// seq's `-t` and uname's `-A` were.
// `-h`/`-V` are NOT declared and are refused, as GNU's fold refuses them
// (`fold -h` -> `fold: invalid option -- 'h'`, exit 1); `--help`/`--version` are declared
// as long-only `SetTrue` flags with the ids `help`/`version`, which is how 04 §2 lets an
// applet opt out of clap's automatic `-h`/`-V` (the pattern `basename`, `dirname`, `sleep`,
// `seq` and `uname` use). Their text is ours (08 §2).

/// 04 §2: the core treats a `SetTrue` flag with one of these ids as glibc's
/// `--help`/`--version` (it ends option processing), which is what lets `command()`
/// disable clap's automatic `-h`/`-V`.
pub const HELP: &str = "help";
pub const VERSION: &str = "version";

/// What a `--help`/`--version` option asks for. glibc prints it from inside the option
/// loop and exits, so it wins over anything after it and loses only to a width error
/// before it (`xdectoumax` exits on the bad value).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// Ids for the ten obsolete `-NUM` option characters (see `command`).
const OBS_IDS: [&str; 10] = [
    "obs-0", "obs-1", "obs-2", "obs-3", "obs-4", "obs-5", "obs-6", "obs-7", "obs-8", "obs-9",
];

/// The same ten option characters as a flat list, for [`AppletImpl::INLINE_SHORT_VALUES`]
/// (`lib.rs`, 04 §2, api-0.45): fold's optstring spells every digit `N::`, so the value
/// of one of these shorts is *the rest of its own word* — the core then hands clap
/// `-N=rest`, and its glibc-style check does not read the characters behind the digit as
/// further option characters (`fold -5x` is the invalid width `5x`, not
/// `invalid option -- 'x'`; measured against the reference).
pub const OBS_LETTERS: &[char] = &['0', '1', '2', '3', '4', '5', '6', '7', '8', '9'];

/// The default width, from `fold.c` (`size_t width = 80;`).
pub const DEFAULT_WIDTH: usize = 80;

/// The largest width GNU accepts: `SIZE_MAX - TAB_WIDTH - 1` in `main` — with
/// `SIZE_MAX = u64::MAX` on the reference (64-bit) that is `18446744073709551606`, and
/// `fold -w 18446744073709551606` succeeds there while `…607` is refused.
pub const MAX_WIDTH: u128 = u64::MAX as u128 - 8 - 1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FoldOptions {
    pub bytes: bool,
    pub spaces: bool,
}

#[derive(Clone, Debug)]
pub struct FoldArgs {
    pub opts: FoldOptions,
    pub width: usize,
    pub operands: Vec<OsString>,
    /// A width GNU refuses. Reported by `run` (exit 1), not as a usage error: GNU's
    /// message has no `Try 'fold --help'` line, which the core adds to a `UsageError`.
    /// `None` is the normal case. With `ctx.options_cut` (api-0.80) the same message is
    /// returned from `parse` as `UsageError::fatal(msg, 1)` instead — see `parse` and
    /// NOTES.md, "In-loop and post-loop checks (api-0.80)".
    pub bad_width: Option<String>,
    /// `--help`/`--version` requested: print and exit 0, without looking at the operands.
    pub display: Option<Display>,
}

// upstream: src/uu/fold/src/fold.rs@dc1efd89 (`uu_app`), adapted as marked below and
// recorded in UPSTREAM.md.
pub fn command() -> clap::Command {
    clap::Command::new("fold") // [adapted: `uucore::util_name()` -> the applet name]
        .about("wrap each input line to fit in specified display width") // [adapted: translate!("fold-about") -> English, as GNU's help says "Wrap input lines in each FILE, writing to standard output."]
        .override_usage("fold [OPTION]... [FILE]...") // [adapted: `format_usage(translate!("fold-usage"))` -> GNU's own usage line]
        // [adapted: upstream leaves clap's automatic `-h`/`-V` + `--help`/`--version`. GNU's
        // fold has only the two long options — `fold -h` is `invalid option -- 'h'` and
        // `fold -V` is `invalid option -- 'V'`, both exit 1 — so they are disabled here and
        // declared long-only below, as `seq`/`uname`/`basename` do (04 §2).]
        .disable_help_flag(true)
        .disable_version_flag(true)
        // [adapted: uucore's localized help template] The last line is [added]: the
        // obsolete `-WIDTH` spelling is part of this command's interface (spec card §2)
        // and GNU's own help does not mention it. It is not a clap argument — the ten
        // digit shorts exist so the option check accepts the form, and `parse` reads the
        // width text from the raw arguments.
        .help_template("{about}\n\nUsage: {usage}\n\nOptions:\n{options}\n\nWith no FILE, or when FILE is -, read standard input.\n\nA WIDTH of the form -WIDTH (for example -40) is the obsolete spelling of -w WIDTH.")
        .infer_long_args(true)
        // [adapted: getopt tolerates a repeated option and the last value wins
        // (`fold -w 5 -w 3` succeeds in the reference); clap refuses a second `-w`
        // without this. Same allowance the `cat` applet makes.]
        .args_override_self(true)
        .arg(
            Arg::new(options::BYTES)
                .long(options::BYTES)
                .short('b')
                .help("count bytes rather than columns")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(options::SPACES)
                .long(options::SPACES)
                .short('s')
                .help("break at spaces")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(options::WIDTH)
                .long(options::WIDTH)
                .short('w')
                .help("use WIDTH columns instead of 80")
                .value_name("WIDTH")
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
            Arg::new(options::FILE)
                .hide(true)
                .action(ArgAction::Append)
                .value_parser(value_parser!(OsString)), // [adapted: paths are bytes]
        )
        // [added: fold's obsolete `-NUM` form — its optstring is
        // "bsw:0::1::2::3::4::5::6::7::8::9::", so every digit is an option character with
        // an *optional attached argument*. Declared as such (with `OBS_LETTERS` in
        // `INLINE_SHORT_VALUES`, 04 §2 api-0.45) so the core's glibc-style check stops
        // the cluster at the digit and clap gets `-N=rest`; the width text itself is
        // taken from the raw arguments in `parse` (upstream removes such an argument in
        // `handle_obsolete` instead, which its own `uumain` then uses).]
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

pub fn parse(m: &clap::ArgMatches, ctx: &ParseCtx) -> Result<FoldArgs, UsageError> {
    let opts = FoldOptions {
        bytes: m.get_flag(options::BYTES),
        spaces: m.get_flag(options::SPACES),
    };
    let operands: Vec<OsString> = m
        .get_many::<OsString>(options::FILE)
        .map(|v| v.cloned().collect())
        .unwrap_or_default();

    // The width and any `--help`/`--version`, replayed in glibc's order (see
    // `upstream::fold::option_events` for why this is not read from `ArgMatches`): a valid
    // assignment is overwritten by a later one (`-w 4 -30` is 30, `-30 -w 4` is 4), an
    // invalid one ends the option loop with an error (`-w x -w 5` reports `‘x’`), and
    // `--help`/`--version` prints and exits where it is met — after an earlier bad width
    // there is nothing to print, and after it the rest is never read.
    let mut width = DEFAULT_WIDTH;
    let mut bad_width = None;
    let mut display = None;
    for ev in crate::upstream::fold::option_events(&ctx.args) {
        match ev {
            crate::upstream::fold::Event::Width(text) => match check_width(&text) {
                Ok(w) => width = w,
                Err(message) => {
                    if ctx.options_cut {
                        // api-0.80 (04 §2, "Value errors before a later getopt error"):
                        // the core's option check failed at the argument *after* these
                        // (`ParseCtx.options_cut`, ctx.rs:56), and `fold.c` refuses this
                        // width *inside* its option loop: the digit cases at fold.c:269
                        // and `case 'w':` at fold.c:280-282 pass `optarg` to
                        // `xdectoumax`, and lib/xdectoint.c:67-72 prints one line and
                        // ends the program (`error (err_exit ? err_exit : EXIT_FAILURE,
                        // …)`, `unreachable ()`). GNU prints this and nothing else:
                        // exit 1, no `Try 'fold --help'` line, nothing read — so it is
                        // returned, not carried to `run()`. Everything `fold.c` checks
                        // after the loop — the operand decision at fold.c:294-300, which
                        // can only report a file-open failure at run time, and option
                        // conflicts, which fold has none — is skipped; an `Ok` here lets
                        // the core print its own getopt error (the value is dropped).
                        return Err(UsageError::fatal(message, 1));
                    }
                    bad_width = Some(message);
                    break;
                }
            },
            crate::upstream::fold::Event::Display(help) => {
                // Never reached on a cut: the core's option check stops at a
                // `--help`/`--version` and reports no getopt error after it, so `ctx.args`
                // with `options_cut` never contains one. The `Ok` this leads to is dropped
                // by the core either way.
                display = Some(if help {
                    Display::Help
                } else {
                    Display::Version
                });
                break;
            }
        }
    }
    Ok(FoldArgs {
        opts,
        width,
        operands,
        bad_width,
        display,
    })
}

/// The text of `fold --help` (stdout, exit 0): clap's rendering of `command()`, whose
/// usage line and option rows follow GNU's. G11 checks that every in-scope option,
/// including the obsolete `-WIDTH`, appears here.
pub fn help_text() -> String {
    command().render_help().to_string()
}

/// The text of `fold --version` (stdout, exit 0). GNU prints its package and copyright;
/// gvnix names itself, as the `seq`, `uname` and `dirname` applets do.
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Fold as gvnix_applet_api::AppletImpl>::META)
}

/// GNU's `xdectoumax (optarg, 1, SIZE_MAX - TAB_WIDTH - 1, "", "invalid number of
/// columns", 0)` — the accept/reject set and the three message forms, measured against the
/// pinned binary:
///
/// | argument | reference |
/// |---|---|
/// | `0`, `00` | `invalid number of columns: ‘0’: Numerical result out of range` (ERANGE) |
/// | `18446744073709551607`, `99999999999999999999999` | `…: Value too large for defined data type` (EOVERFLOW) |
/// | `abc`, `5x`, ``, `-5`, `-0`, `5 ` | `invalid number of columns: ‘…’` (no errno text) |
/// | ` 5`, `+5`, `0005` | accepted (C `strtol`: leading blanks, an explicit `+`) |
pub fn check_width(text: &str) -> Result<usize, String> {
    let illegal = |e: Option<i32>| {
        let mut message = format!("invalid number of columns: {}", quote_arg(text));
        if let Some(code) = e {
            // GNU writes the errno with `error (0, errno, …)`; the text comes from the C
            // library, as it does there (ERANGE = 34, EOVERFLOW = 75 on Linux).
            message.push_str(&format!(
                ": {}",
                error_text(&std::io::Error::from_raw_os_error(code))
            ));
        }
        message
    };
    let s = text.trim_start_matches([' ', '\t', '\n', '\r', '\u{b}', '\u{c}']);
    let digits = match s.strip_prefix('+') {
        // A leading `-` never yields a width: `fold -w -5` and `fold -w -0` are rejected
        // without an errno suffix in the reference (an unsigned conversion refuses the
        // sign), so they take the `illegal(None)` path below.
        Some(rest) => rest,
        None if s.starts_with('-') => return Err(illegal(None)),
        None => s,
    };
    if digits.is_empty() || !digits.as_bytes().iter().all(u8::is_ascii_digit) {
        return Err(illegal(None));
    }
    let value: u128 = match digits.parse() {
        Ok(v) => v,
        // More digits than any integer type holds: the reference says EOVERFLOW.
        Err(_) if digits.bytes().all(|b| b.is_ascii_digit()) => return Err(illegal(Some(75))),
        Err(_) => return Err(illegal(None)),
    };
    if value == 0 {
        return Err(illegal(Some(34))); // ERANGE
    }
    if value > MAX_WIDTH {
        return Err(illegal(Some(75))); // EOVERFLOW
    }
    Ok(value as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::getopt::OptTable;

    /// What the core does: clap first, then `parse` with the raw arguments in `ParseCtx`.
    fn parse_of(argv: &[&str]) -> Result<FoldArgs, String> {
        let c = command();
        // What the core hands clap: the ten digit shorts rewritten to `-N=rest`
        // (`registry.rs` `clap_args`, `AppletImpl::INLINE_SHORT_VALUES`); `parse` still
        // sees the arguments as typed (`ParseCtx.args`).
        let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
        let given = OptTable::new(&c).inline_optional_shorts(&raw, OBS_LETTERS);
        match c.try_get_matches_from(std::iter::once("fold".into()).chain(given)) {
            Ok(m) => {
                let ctx = ParseCtx {
                    prog: "fold".into(),
                    args: raw,
                    ..Default::default()
                };
                parse(&m, &ctx).map_err(|e| e.message)
            }
            Err(e) => Err(e.to_string()),
        }
    }

    fn a(argv: &[&str]) -> FoldArgs {
        parse_of(argv).expect("parses")
    }

    #[test]
    fn no_arguments_folds_stdin_at_80_columns() {
        let x = a(&[]);
        assert_eq!(x.opts, FoldOptions::default());
        assert_eq!(x.width, DEFAULT_WIDTH);
        assert!(x.operands.is_empty());
        assert_eq!(x.bad_width, None);
    }

    #[test]
    fn every_in_scope_flag_in_every_spelling() {
        for f in ["-b", "--bytes"] {
            assert!(a(&[f]).opts.bytes, "{f}");
        }
        for f in ["-s", "--spaces"] {
            assert!(a(&[f, "-w", "10"]).opts.spaces, "{f}");
        }
        for f in ["-w", "--width"] {
            assert_eq!(a(&[f, "7"]).width, 7, "{f}");
        }
        // attached and `=` forms, and abbreviations (getopt_long matches a unique prefix)
        assert_eq!(a(&["-w7"]).width, 7);
        assert_eq!(a(&["--width=9"]).width, 9);
        assert_eq!(a(&["--wid", "9"]).width, 9);
        assert_eq!(a(&["--w", "9"]).width, 9);
        assert!(a(&["--byte"]).opts.bytes);
        // the last value wins, as it does in GNU
        assert_eq!(a(&["-w", "5", "-w", "3"]).width, 3);
        assert_eq!(a(&["-w5", "-w3"]).width, 3);
    }

    #[test]
    fn flags_cluster_and_combine_with_operands() {
        let x = a(&["-bs", "-w", "10", "a.txt", "-"]);
        assert!(x.opts.bytes && x.opts.spaces);
        assert_eq!(x.operands, [OsString::from("a.txt"), OsString::from("-")]);
        // options after an operand are permuted (glibc does)
        let y = a(&["a.txt", "-s"]);
        assert!(y.opts.spaces);
    }

    #[test]
    fn the_obsolete_width_is_taken_from_the_arguments_like_glibc() {
        for (argv, width) in [
            (vec!["-20"], 20usize),
            (vec!["-5", "-s", "f.txt"], 5),
            (vec!["-s2"], 2),
            (vec!["-w", "4", "-30"], 30), // the last value given on the command line wins
        ] {
            assert_eq!(parse_of(&argv).expect("parses").width, width, "{argv:?}");
        }
        let x = a(&["-b20"]);
        assert!(x.opts.bytes);
        assert_eq!(x.width, 20);
        // after `--` it is a file name
        let y = a(&["--", "-20"]);
        assert_eq!(y.operands, [OsString::from("-20")]);
        assert_eq!(y.width, DEFAULT_WIDTH);
    }

    #[test]
    fn an_obsolete_width_alone_is_a_value_error_not_an_option_error() {
        // `fold -2b` and `fold -0` in the reference: the width text is the rest of the
        // token, and both are reported by the width check.
        let x = a(&["-2b"]);
        assert_eq!(
            x.bad_width.as_deref(),
            Some("invalid number of columns: ‘2b’")
        );
        let y = a(&["-0"]);
        assert_eq!(
            y.bad_width.as_deref(),
            Some("invalid number of columns: ‘0’: Numerical result out of range")
        );
    }

    #[test]
    fn width_values_are_accepted_and_refused_as_xdectoumax_does() {
        // Measured against the pinned binary.
        assert_eq!(check_width("1"), Ok(1));
        assert_eq!(check_width("80"), Ok(80));
        assert_eq!(check_width("0005"), Ok(5));
        assert_eq!(check_width(" 5"), Ok(5));
        assert_eq!(check_width("+5"), Ok(5));
        assert_eq!(
            check_width(&MAX_WIDTH.to_string()),
            Ok("18446744073709551606".parse().unwrap())
        );
        let err = |w: &str| check_width(w).unwrap_err();
        assert_eq!(
            err("0"),
            "invalid number of columns: ‘0’: Numerical result out of range"
        );
        assert_eq!(
            err("00"),
            "invalid number of columns: ‘00’: Numerical result out of range"
        );
        assert_eq!(
            err("18446744073709551607"),
            "invalid number of columns: ‘18446744073709551607’: Value too large for defined data type"
        );
        assert_eq!(
            err("99999999999999999999999"),
            "invalid number of columns: ‘99999999999999999999999’: Value too large for defined data type"
        );
        for w in ["", "abc", "5x", "5 ", "-5", "-0", " ", "1e3", "0x5"] {
            assert_eq!(
                err(w),
                format!("invalid number of columns: {}", quote_arg(w)),
                "{w}"
            );
        }
    }

    #[test]
    fn options_gnu_does_not_have_are_refused() {
        // `fold -c` / `--characters` are uutils' extension, not GNU 9.4's; the exact text
        // is the core's (glibc's), which is what the reference prints. `-h` and `-V` are
        // the same: GNU's fold has no short help/version (`invalid option -- 'h'`).
        for bad in [
            "-c",
            "--characters",
            "-x",
            "-h",
            "-V",
            "--definitely-invalid",
        ] {
            assert!(parse_of(&[bad]).is_err(), "{bad}");
        }
    }

    /// The reference, measured: `fold --help` and `fold --version` print and exit 0, the
    /// two short forms are usage errors, and a bad width before `--help` wins over it
    /// because `xdectoumax` exits from inside the option loop.
    #[test]
    fn help_and_version_are_the_applets_own_long_only_options() {
        let r = gvnix_applet_api::testing::run::<crate::Fold>(&["--help"], b"abc\n");
        assert_eq!(r.code, 0, "--help");
        let out = String::from_utf8_lossy(&r.stdout).into_owned();
        assert!(out.contains("Usage: fold [OPTION]... [FILE]..."), "{out}");
        assert!(out.contains("-b, --bytes"), "{out}");
        assert!(
            r.stderr.is_empty(),
            "--help writes to stderr: {:?}",
            r.stderr
        );

        let r = gvnix_applet_api::testing::run::<crate::Fold>(&["--version"], b"abc\n");
        assert_eq!(r.code, 0, "--version");
        let out = String::from_utf8_lossy(&r.stdout).into_owned();
        assert!(
            out.starts_with("fold (gvnix, GNU coreutils compatible) 9.4\n"),
            "{out}"
        );
        // the input was never read, and no operand was opened (glibc exits in the loop)
        assert!(!out.contains("abc"), "{out}");

        for f in ["--hel", "--ver"] {
            let r = gvnix_applet_api::testing::run::<crate::Fold>(&[f], b"abc\n");
            assert_eq!(r.code, 0, "{f} is glibc's prefix match");
        }

        for f in ["-h", "-V"] {
            let r = gvnix_applet_api::testing::run::<crate::Fold>(&[f], b"abc\n");
            let err = String::from_utf8_lossy(&r.stderr).into_owned();
            let ch = f.trim_start_matches('-'); // glibc names the option character
            assert_eq!(r.code, 1, "{f}");
            assert_eq!(
                err,
                format!(
                    "fold: invalid option -- '{ch}'\nTry 'fold --help' for more information.\n"
                ),
                "{f}"
            );
            assert!(r.stdout.is_empty(), "{f} wrote to stdout");
        }
    }

    #[test]
    fn a_bad_width_before_help_is_all_the_reference_prints() {
        // `-w x --help` -> the width error, exit 1, no help (`xdectoumax` exits there).
        let x = a(&["-w", "x", "--help"]);
        assert_eq!(
            x.bad_width.as_deref(),
            Some("invalid number of columns: ‘x’")
        );
        assert_eq!(x.display, None);
        // `-2b --version` is the same with the obsolete form.
        let y = a(&["-2b", "--version"]);
        assert_eq!(
            y.bad_width.as_deref(),
            Some("invalid number of columns: ‘2b’")
        );
        assert_eq!(y.display, None);
        // After it, the help wins and the rest of the line is never read.
        let z = a(&["--help", "-w", "x"]);
        assert_eq!(z.display, Some(Display::Help));
        assert_eq!(z.bad_width, None);
        // A valid width before it changes nothing: the help still prints.
        let w = a(&["-w", "5", "--help"]);
        assert_eq!(w.display, Some(Display::Help));
        // `-w` takes the next argument whatever it is, so this is a width error.
        let v = a(&["-w", "--help"]);
        assert_eq!(
            v.bad_width.as_deref(),
            Some("invalid number of columns: ‘--help’")
        );
        assert_eq!(v.display, None);
    }

    #[test]
    fn the_help_lists_every_in_scope_option_and_neither_short_flag() {
        // clap renders a value option as `--width <WIDTH>` where GNU writes
        // `--width=WIDTH`; the help text is ours either way (08 §2), so this only checks
        // that every in-scope option is offered and that the short help/version flags
        // GNU does not have are not. One G5 row pins the refusals.
        let help = help_text();
        for f in [
            "-b, --bytes",
            "-s, --spaces",
            "-w, --width",
            "[FILE]",
            "-WIDTH",
            "--help",
            "--version",
        ] {
            assert!(help.contains(f), "{f} missing from --help:\n{help}");
        }
        for f in ["-h, --help", "-V, --version", "--characters"] {
            assert!(!help.contains(f), "{f} is not fold's option:\n{help}");
        }
        assert!(
            version_text().starts_with("fold (gvnix, GNU coreutils compatible) 9.4\n"),
            "{}",
            version_text()
        );
    }

    /// What the core does for an applet with `OPTIONS_IN_ORDER` (`registry.rs:217-234`):
    /// the option table runs first; when it fails at argument *k*, `parse()` is called
    /// on the arguments before *k* with `options_cut = true` (clap gets them in the
    /// rewritten form the dispatcher passes, `clap_args`), and an error it returns there
    /// is the one the user sees. Without a getopt error `parse()` sees everything and
    /// `options_cut` is false.
    fn core_parse(argv: &[&str]) -> Result<FoldArgs, UsageError> {
        let cmd = command();
        let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
        let (args, cut): (Vec<OsString>, bool) = match OptTable::new(&cmd).check_at(&raw) {
            Ok(_) => (raw, false),
            Err((at, _)) => (raw[..at].to_vec(), true),
        };
        let given = OptTable::new(&cmd).inline_optional_shorts(&args, OBS_LETTERS);
        let m = cmd
            .try_get_matches_from(std::iter::once("fold".into()).chain(given))
            .expect("clap takes the arguments before the option getopt failed on");
        let ctx = ParseCtx {
            prog: "fold".into(),
            args,
            options_cut: cut,
            ..Default::default()
        };
        parse(&m, &ctx)
    }

    // --- api-0.80: `OPTIONS_IN_ORDER` (04 §2, "Value errors before a later getopt error")

    #[test]
    fn an_in_loop_width_error_is_reported_before_a_later_getopt_error() {
        // `fold.c` refuses a width *inside* its option loop: the digit cases at fold.c:269
        // and `case 'w':` at fold.c:280-282 pass `optarg` to `xdectoumax`, and lib/xdect
        // ont.c:67-72 prints one line and ends the program (`error (EXIT_FAILURE, …)`,
        // `unreachable ()`). So on a cut the refused width is the error returned: GNU's
        // exit code 1 and no `Try 'fold --help'` line (`UsageError::fatal`).
        for (argv, want) in [
            (vec!["-w", "x", "-w"], "invalid number of columns: ‘x’"),
            (vec!["-w", "x", "-Q"], "invalid number of columns: ‘x’"),
            (vec!["-w", "x", "--bogus"], "invalid number of columns: ‘x’"),
            (vec!["--width", "x", "-Q"], "invalid number of columns: ‘x’"),
            (
                vec!["--width=x", "--bogus"],
                "invalid number of columns: ‘x’",
            ),
            (
                vec!["f.txt", "-w", "x", "-Q"],
                "invalid number of columns: ‘x’",
            ),
            (vec!["-2b", "-w"], "invalid number of columns: ‘2b’"),
            (vec!["-2b", "-Q"], "invalid number of columns: ‘2b’"),
            (vec!["-2b", "--bogus"], "invalid number of columns: ‘2b’"),
            (vec!["-2x", "-Q"], "invalid number of columns: ‘2x’"),
        ] {
            let e = core_parse(&argv).unwrap_err();
            assert_eq!(e.message, want, "{argv:?}");
            assert_eq!(
                e.code,
                Some(1),
                "{argv:?}: `xdectoumax` exits with EXIT_FAILURE from the loop",
            );
            assert!(!e.hint, "{argv:?}: a refused width prints no Try line");
        }
    }

    #[test]
    fn without_a_cut_the_same_width_error_is_carried_to_run() {
        // Nothing is cut (no getopt error anywhere), so the old shape is kept: the refusal
        // is an error record printed by `run.rs`, not a `UsageError` — that is what keeps
        // the no-`Try`-line shape of the `fold-err-width-*` goldens.
        for (argv, want) in [
            (vec!["-w", "x"], "invalid number of columns: ‘x’"),
            (vec!["-2b"], "invalid number of columns: ‘2b’"),
            (vec!["f.txt", "-w", "x"], "invalid number of columns: ‘x’"),
        ] {
            let x = core_parse(&argv).expect("no getopt error, so no cut");
            assert_eq!(x.bad_width.as_deref(), Some(want), "{argv:?}");
        }
    }

    #[test]
    fn a_cut_returns_ok_for_what_gnu_checks_after_its_loop() {
        // After its loop `fold.c:294-300` only decides the operand list (`if (argc ==
        // optind)` → stdin, else one `fold_file` per FILE); it reports nothing about
        // the arguments, and fold has no option conflicts. A missing file is a run-time
        // error (`run.rs`), behind getopt's error: with `-w 5 nope -Q` the reference prints
        // `invalid option -- 'Q'` and never opens `nope` (golden
        // `fold-order-post-loop-operand`), so the cut parse answers `Ok` and the core
        // prints its own error. Only the reporting after the loop is skipped, not the
        // parse itself: the valid width is still taken.
        let x = core_parse(&["-w", "5", "nope", "-Q"]).expect("Ok: the core reports -Q");
        assert_eq!(x.bad_width, None, "the operand is not an in-loop check");
        assert_eq!(x.width, 5, "only the reporting is skipped, not the parse");
        // without the cut, `-w 5 nope` parses cleanly and `nope` is reported by `run`
        // (goldens `fold-err-missing-file`, `fold-err-two-missing-files`)
        let y = parse_of(&["-w", "5", "nope"]).expect("parses");
        assert_eq!(y.bad_width, None);
        assert_eq!(y.operands, [OsString::from("nope")]);
        // `-Q` first cuts to nothing: the applet reports no error of its own, so the
        // core's getopt message is what GNU prints (`fold-order-getopt-wins-*`).
        for argv in [vec!["-Q", "-w", "x"], vec!["-Q", "-2b"]] {
            let e = core_parse(&argv).expect("the cut is empty, so Ok");
            assert_eq!(e.bad_width, None, "{argv:?}");
            let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
            let (_, msg) = OptTable::new(&command()).check_at(&raw).err().unwrap();
            assert_eq!(msg, "invalid option -- 'Q'", "{argv:?}");
        }
    }
}
