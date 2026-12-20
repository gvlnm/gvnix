use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2): `-L, --logical`, `-P, --physical`, `--help`,
// `--version`, and the hidden operands that GNU accepts, warns about and ignores
// (pitfall 4). `command()` starts from upstream `uu_app()`
// (`vendor/uutils-coreutils/src/uu/pwd/src/pwd.rs:139-166`), adapted as noted there.
//
// GNU's optstring is `"LP"` (pwd.c's `getopt_long (argc, argv, "LP", longopts,
// nullptr)`), with no leading `+`: glibc **permutes**, so an option word after an
// operand is still an option, and the operand list is only the words that are not
// options (measured 2026-12-07, `x -L` with a good `$PWD` prints `$PWD`; `x -q` is
// `invalid option -- 'q'`; `x --help` prints the help). With `POSIXLY_CORRECT` in the
// environment glibc stops at the first operand instead, and everything after it is an
// operand (measured: `POSIXLY_CORRECT=1 pwd x --help` warns about `--help` and prints
// the directory, exit 0). `parse()` cannot ask the environment which of the two it is,
// so the `Command` is written for the more permissive one — `trailing_var_arg`, which
// 04 §6 names for exactly this — and the scan below reads the option words itself,
// reporting the two glibc messages for the words the core's `require_order` check
// leaves alone. `--help`/`--version` are `SetTrue` flags with the ids
// `help`/`version`; 04 §2: the core ends option processing at the first of those, as
// glibc's option loop does (they print and exit before any later argument is looked
// at, so `--help --bogus` prints the help).
//
// The last of `-L`/`-P` wins (pitfall 5, measured: `pwd -P -L` prints the logical
// name, `pwd -L -P` the physical one). clap's one-directional `overrides_with`
// cannot tell the two orders apart — upstream declares only
// `-P`.overrides_with(`-L`) — so `parse()` scans `ParseCtx::args` for the option
// occurrences in command-line order, the way `chown` and `cut` do (08 §1.1).

/// The option ids, taken from upstream (`pwd.rs:17-19`) so `command()` and `parse()`
/// read as upstream's. `HELP`/`VERSION` are ours: upstream gets those from clap.
mod options {
    pub const LOGICAL: &str = "logical";
    pub const PHYSICAL: &str = "physical";
    pub const OPERANDS: &str = "operands";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

/// The long options, in GNU's `longopts` order (pwd.c:189-192), with whether each
/// takes a value: none does. The scan reads option occurrences in command-line order
/// from these, the way glibc's option loop does.
const LONG_OPTIONS: &[(&str, bool)] = &[
    ("logical", false),
    ("physical", false),
    ("help", false),
    ("version", false),
];

/// Which name of the working directory to print.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// `-L`: `$PWD` when it names the current directory, else the physical name.
    Logical,
    /// `-P`: the physical name.
    Physical,
}

/// The text of `--help`/`--version` that ends the run (stdout, exit 0).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// The validated arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PwdArgs {
    /// `-L`/`-P` (the last of them wins), or `None` when neither was given: then
    /// `POSIXLY_CORRECT` picks the default (pitfall 3), checked in `run()` because
    /// it is the stage environment, not these arguments (04 §2).
    pub mode: Option<Mode>,
    /// Non-option operands: ignored, but they draw GNU's warning (pitfall 4).
    pub operands: Vec<OsString>,
    /// Set instead when `--help`/`--version` was the option acted on.
    pub display: Option<Display>,
}

// upstream: src/uu/pwd/src/pwd.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uu_app`),
// adapted: `--help`/`--version` are ordinary flags rather than clap's built-ins (GNU has
// no short `-h`/`-V` for pwd, so clap's automatic ones would print a usage gvnix must not
// emit for `-h`), GNU's help wording and option order, and `trailing_var_arg` — the
// permissive half of GNU's two option-reading modes, so that an option word after an
// operand reaches `parse()`, which reads the environment to decide what to do with it
// (see the header; upstream leaves it to clap's default, which permutes). Kept from
// upstream: `infer_long_args(true)`, the option ids, and the hidden `Append` positional
// that makes operands a warning rather than an error.
pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("pwd")
        .about("Print the full filename of the current working directory.")
        .override_usage("pwd [OPTION]...")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .infer_long_args(true)
        .args_override_self(true)
        // The permissive half of GNU's option reading: everything after the first
        // operand reaches `parse()` as an operand, which is what GNU does with
        // `POSIXLY_CORRECT` set and what the scan does with everything after an unknown
        // option otherwise (see the header).
        .trailing_var_arg(true)
        .arg(
            Arg::new(LOGICAL)
                .short('L')
                .long(LOGICAL)
                .action(ArgAction::SetTrue)
                .help("use PWD from environment, even if it contains symlinks"),
        )
        .arg(
            Arg::new(PHYSICAL)
                .short('P')
                .long(PHYSICAL)
                .action(ArgAction::SetTrue)
                .help("avoid all symlinks"),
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
            Arg::new(OPERANDS)
                .action(ArgAction::Append)
                .num_args(1..)
                .value_parser(value_parser!(OsString))
                .trailing_var_arg(true)
                .hide(true),
        )
}

/// The text of `pwd --help` (stdout, exit 0): GNU 9.4's, measured byte for byte in the
/// reference image (`/usr/bin/pwd --help`, `LC_ALL=C.UTF-8`, 2026-12-02); the usage line
/// names the tool, not its path, as GNU's does when invoked as `pwd`.
pub fn help_text() -> String {
    HELP.to_string()
}

const HELP: &str = r#"Usage: pwd [OPTION]...
Print the full filename of the current working directory.

  -L, --logical   use PWD from environment, even if it contains symlinks
  -P, --physical  avoid all symlinks
      --help        display this help and exit
      --version     output version information and exit

If no option is specified, -P is assumed.

NOTE: your shell may have its own version of pwd, which usually supersedes
the version described here.  Please refer to your shell's documentation
for details about the options it supports.

GNU coreutils online help: <https://www.gnu.org/software/coreutils/>
Report any translation bugs to <https://translationproject.org/team/>
Full documentation <https://www.gnu.org/software/coreutils/pwd>
or available locally via: info '(coreutils) pwd invocation'
"#;

/// The text of `pwd --version` (stdout, exit 0). GNU prints its package and copyright;
/// gvnix names itself, as the other applets do.
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Pwd as gvnix_applet_api::AppletImpl>::META)
}

/// What one occurrence of an option in `ParseCtx::args` sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seen {
    Mode(Mode),
    Display(Display),
}

/// glibc's option loop over `args`: which `-L`/`-P` comes last, whether `--help` or
/// `--version` was seen (and where), and the operands. Only vectors the core accepted
/// reach this (04 §2), so every option here names exactly one of `LONG_OPTIONS` or one
/// of the two short flags.
struct Scan {
    last_mode: Option<Mode>,
    /// `Some` with the index of the first `--help`/`--version` occurrence.
    display: Option<(usize, Display)>,
    operands: Vec<OsString>,
    /// The first option word that is not one of ours, with its index, as the glibc
    /// message naming it. Before the first operand the core reports these itself
    /// (04 §2); after one, with glibc permuting, `parse()` reports it — as GNU's `pwd`
    /// does, by exiting 1 at it.
    bad_option: Option<(usize, String)>,
}

fn scan(c: &ParseCtx) -> Scan {
    let args = &c.args;
    let mut s = Scan {
        last_mode: None,
        display: None,
        operands: Vec::new(),
        bad_option: None,
    };
    // glibc's `POSIXLY_CORRECT` switch: with it, option reading stops at the first
    // operand. The stage environment, read as data (04 §2), the same way `run()` reads
    // it for the default mode (pitfall 3).
    let posixly_correct = c.env.contains_key(std::ffi::OsStr::new("POSIXLY_CORRECT"));
    let mut only_operands = false;
    for (i, a) in args.iter().enumerate() {
        let b = a.as_encoded_bytes();
        if only_operands {
            s.operands.push(a.clone());
            continue;
        }
        if b == b"--" {
            // glibc: a lone `--` ends option processing.
            only_operands = true;
            continue;
        }
        if b.starts_with(b"--") {
            // An abbreviation counts when it names exactly one long option; the core
            // has already refused the ambiguous cases before an operand (04 §2).
            let word = &b[2..];
            let has_value = word.contains(&b'=');
            let name = word
                .iter()
                .position(|c| *c == b'=')
                .map_or(word, |p| &word[..p]);
            let name = String::from_utf8_lossy(name).into_owned(); // lint: allow(lossy) only to match option names
            let hits: Vec<(&str, bool)> = LONG_OPTIONS
                .iter()
                .filter(|(o, _)| o.starts_with(name.as_str()))
                .cloned()
                .collect();
            match hits.as_slice() {
                [one] => {
                    if has_value {
                        // glibc: the option is known, but it takes no value.
                        s.bad_option.get_or_insert_with(|| {
                            (i, format!("option '--{name}' doesn't allow an argument"))
                        });
                        continue;
                    }
                    let seen = match one.0 {
                        "logical" => Seen::Mode(Mode::Logical),
                        "physical" => Seen::Mode(Mode::Physical),
                        "help" => Seen::Display(Display::Help),
                        _ => Seen::Display(Display::Version),
                    };
                    s.apply(i, seen);
                }
                // No option of ours begins with these bytes: glibc's
                // `unrecognized option '<word>'`, with the `=value` part it was given.
                [] => {
                    s.bad_option
                        .get_or_insert_with(|| (i, format!("unrecognized option '{}'", lossy(a))));
                }
                // Ambiguous abbreviation: refused by the core's option check before
                // `parse()` runs (04 §2), where the list above is GNU's `longopts`.
                _ => {}
            }
            continue;
        }
        if b.first() != Some(&b'-') || b.len() < 2 {
            // An operand. With `POSIXLY_CORRECT` this and everything after it is one;
            // without it, glibc permutes and the option words later on are read below.
            only_operands = posixly_correct;
            s.operands.push(a.clone());
            continue;
        }
        let Ok(cluster) = std::str::from_utf8(&b[1..]) else {
            continue; // bytes we cannot read hold no option letters
        };
        for c in cluster.chars() {
            match c {
                'L' => s.apply(i, Seen::Mode(Mode::Logical)),
                'P' => s.apply(i, Seen::Mode(Mode::Physical)),
                // glibc's `invalid option -- '<letter>'`, and GNU's `pwd` exits at it.
                _ => {
                    s.bad_option
                        .get_or_insert_with(|| (i, format!("invalid option -- '{c}'")));
                }
            }
        }
    }
    s
}

/// An argument as glibc prints it in a message: the bytes, lossily. `UsageError`'s
/// message is a `String`, so a non-UTF-8 option word prints with `U+FFFD` here.
fn lossy(a: &OsStr) -> String {
    a.to_string_lossy().into_owned() // lint: allow(lossy) an option word, to name it back
}

impl Scan {
    fn apply(&mut self, i: usize, seen: Seen) {
        match seen {
            Seen::Mode(m) => self.last_mode = Some(m),
            Seen::Display(d) => {
                if self.display.is_none() {
                    self.display = Some((i, d));
                }
            }
        }
    }
}

// upstream: src/uu/pwd/src/pwd.rs (`uumain`, lines 99-137), adapted: the flags are
// applied in command-line order by `scan` rather than read back from clap (the last of
// `-L`/`-P` must win in both orders — see the header), the result goes into `PwdArgs`,
// the `$PWD` check and the printing happen in `run()`, and the warning for the operands
// is `run()`'s line rather than uucore's `show_error!`.
pub fn parse(m: &clap::ArgMatches, c: &ParseCtx) -> Result<PwdArgs, UsageError> {
    use options::*;
    let s = scan(c);
    // glibc acts on the option words in command-line order, so the run is decided by
    // whichever of them comes first: a `--help`/`--version` (print and exit 0) or a word
    // that is not one of ours (complain and exit 1). clap's flags are the same line as
    // the core saw it — option processing ended at the first `--help`/`--version`
    // (04 §2) — so a flag that is set where the scan saw none names an argument past
    // the end of what the core left: last in the order, which the scan can then only
    // agree with. The direct `parse()` calls of the unit tests consult both views.
    let mut shown = s.display;
    if shown.is_none() && m.get_flag(HELP) {
        shown = Some((c.args.len(), Display::Help));
    }
    if shown.is_none() && m.get_flag(VERSION) {
        shown = Some((c.args.len(), Display::Version));
    }
    match (shown, s.bad_option) {
        (Some((si, _)), Some((bi, msg))) if bi < si => Err(UsageError::new(msg)),
        (Some((_, d)), _) => Ok(display(d)),
        (None, Some((_, msg))) => Err(UsageError::new(msg)),
        (None, None) => Ok(PwdArgs {
            mode: s.last_mode,
            // glibc's operand list: the words that are not options, which with
            // `POSIXLY_CORRECT` includes the option-looking ones after the first
            // operand. clap's `OPERANDS` (the same hidden positional the core checked
            // against) holds the same words in every case bar one — an option word
            // after an operand with `POSIXLY_CORRECT` unset, which `trailing_var_arg`
            // sweeps in here and the scan keeps as the option it is — and only ever
            // decides whether the warning line is printed (`run()`'s `!args.operands
            // .is_empty()`), so the difference cannot show.
            operands: s.operands,
            display: None,
        }),
    }
}

fn display(d: Display) -> PwdArgs {
    PwdArgs {
        mode: None,
        operands: Vec::new(),
        display: Some(d),
    }
}

#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ctx_env(args, &[])
}

/// The same, with the stage environment the scan reads (`POSIXLY_CORRECT`).
#[cfg(test)]
pub(crate) fn ctx_env(args: &[&str], env: &[(&str, &str)]) -> ParseCtx {
    ParseCtx {
        prog: "pwd".into(),
        args: args.iter().map(OsString::from).collect(),
        env: env
            .iter()
            .map(|(k, v)| (OsString::from(k), OsString::from(v)))
            .collect(),
        ..Default::default()
    }
}

/// The matches the core would hand `parse()` for a vector it accepts — its own check,
/// then clap (04 §2). Vectors the core *rejects* are not reachable this way, so the
/// usage errors they produce are tested through `gvnix_applet_api::testing::run`.
#[cfg(test)]
pub(crate) fn matches_for(args: &[&str]) -> ArgMatches {
    command()
        .try_get_matches_from(std::iter::once("pwd").chain(args.iter().copied()))
        .unwrap_or_else(|e| panic!("clap must accept {args:?}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> PwdArgs {
        parse(&matches_for(args), &ctx_for(args)).expect("parse")
    }

    /// The same line with `POSIXLY_CORRECT` in the environment.
    fn pp(args: &[&str]) -> PwdArgs {
        parse(
            &matches_for(args),
            &ctx_env(args, &[("POSIXLY_CORRECT", "1")]),
        )
        .expect("parse")
    }

    #[test]
    fn no_options_means_no_explicit_mode() {
        let a = p(&[]);
        assert_eq!(a.mode, None);
        assert!(a.operands.is_empty());
        assert_eq!(a.display, None);
    }

    #[test]
    fn each_option_names_its_mode() {
        assert_eq!(p(&["-L"]).mode, Some(Mode::Logical));
        assert_eq!(p(&["--logical"]).mode, Some(Mode::Logical));
        assert_eq!(p(&["-P"]).mode, Some(Mode::Physical));
        assert_eq!(p(&["--physical"]).mode, Some(Mode::Physical));
        // long abbreviations, as the core accepts them (04 §2)
        assert_eq!(p(&["--log"]).mode, Some(Mode::Logical));
        assert_eq!(p(&["--phys"]).mode, Some(Mode::Physical));
    }

    /// Pitfall 5, measured in the reference image 2026-12-02: `-P -L` prints the
    /// logical name and `-L -P` the physical one — the last option wins, in either
    /// order, including clusters and mixed short/long forms.
    #[test]
    fn the_last_of_logical_and_physical_wins() {
        assert_eq!(p(&["-P", "-L"]).mode, Some(Mode::Logical));
        assert_eq!(p(&["-L", "-P"]).mode, Some(Mode::Physical));
        assert_eq!(p(&["-L", "-P", "-L"]).mode, Some(Mode::Logical));
        assert_eq!(p(&["-P", "-L", "-P"]).mode, Some(Mode::Physical));
        assert_eq!(p(&["-PL"]).mode, Some(Mode::Logical)); // L last in the cluster
        assert_eq!(p(&["-LP"]).mode, Some(Mode::Physical)); // P last in the cluster
        assert_eq!(p(&["-P", "--logical"]).mode, Some(Mode::Logical));
        assert_eq!(p(&["--physical", "-L"]).mode, Some(Mode::Logical));
    }

    /// Pitfall 4 with glibc permuting (no `POSIXLY_CORRECT`): the operand list is only
    /// the words that are not options, and an option word after an operand still sets
    /// the mode — measured in the reference image 2026-12-07: `pwd x -L` with a good
    /// `$PWD` prints `$PWD` and warns about `x`.
    #[test]
    fn operands_are_kept_and_do_not_end_option_reading_for_the_mode() {
        assert_eq!(p(&["x"]).operands, vec![OsString::from("x")]);
        assert_eq!(p(&["x", "-L"]).operands, vec![OsString::from("x")]);
        assert_eq!(p(&["x", "-L"]).mode, Some(Mode::Logical));
        assert_eq!(p(&["--", "-L"]).operands, vec![OsString::from("-L")]);
        assert_eq!(p(&["--", "-L"]).mode, None);
        assert_eq!(p(&["-L", "x"]).mode, Some(Mode::Logical));
        assert_eq!(p(&["-L", "x"]).operands, vec![OsString::from("x")]);
        // a lone `-` is an operand
        assert_eq!(p(&["-"]).operands, vec![OsString::from("-")]);
    }

    /// With `POSIXLY_CORRECT`, glibc stops reading options at the first operand, so the
    /// option words after it are operands and do not reach the mode (measured
    /// 2026-12-07: `POSIXLY_CORRECT=1 pwd x --help` warns and prints the directory).
    #[test]
    fn posixly_correct_makes_everything_after_an_operand_an_operand() {
        assert_eq!(pp(&["x", "-L"]).mode, None);
        assert_eq!(
            pp(&["x", "-L"]).operands,
            ["x", "-L"].map(OsString::from).to_vec()
        );
        assert_eq!(pp(&["x", "--help"]).display, None);
        assert_eq!(pp(&["-L", "x"]).mode, Some(Mode::Logical));
        // without it, the same line displays the help
        assert_eq!(p(&["x", "--help"]).display, Some(Display::Help));
    }

    /// An unknown option after an operand is still an unknown option: glibc's message,
    /// and GNU's `pwd` exits 1 there (measured 2026-12-07 for `pwd x -q` and
    /// `pwd x --bogus`). The core's own option check stops at the first operand
    /// (04 §2, `require_order`), so these are the applet's to report.
    #[test]
    fn an_unknown_option_after_an_operand_is_a_usage_error() {
        for (args, msg) in [
            (&["x", "-q"][..], "invalid option -- 'q'"),
            (&["x", "--bogus"][..], "unrecognized option '--bogus'"),
            (&["x", "-PL", "-z"][..], "invalid option -- 'z'"),
            (
                &["x", "--logical=y"][..],
                "option '--logical' doesn't allow an argument",
            ),
        ] {
            let e = parse(&matches_for(args), &ctx_for(args))
                .err()
                .unwrap_or_else(|| panic!("{args:?} must be a usage error"));
            assert_eq!(e.message, msg, "{args:?}");
        }
        // with POSIXLY_CORRECT the same words are operands, and the run warns instead
        assert_eq!(
            pp(&["x", "-q"]).operands,
            ["x", "-q"].map(OsString::from).to_vec()
        );
        assert_eq!(pp(&["x", "--bogus"]).operands.len(), 2);
    }

    #[test]
    fn help_and_version_display_and_win() {
        assert_eq!(p(&["--help"]).display, Some(Display::Help));
        assert_eq!(p(&["--version"]).display, Some(Display::Version));
        // before anything else on the line (glibc prints and exits in the loop)
        assert_eq!(p(&["--help", "-L", "x"]).display, Some(Display::Help));
        assert_eq!(p(&["-L", "--version", "x"]).display, Some(Display::Version));
        assert_eq!(p(&["--help", "--version"]).display, Some(Display::Help));
    }

    /// `testing::run` runs the core's option check too, so the vectors `matches_for`
    /// cannot reach are covered here (04 §2).
    #[test]
    fn bad_options_are_refused_before_parse() {
        for args in [
            &["--bogus"][..],
            &["-x"][..],
            &["-L", "-x"][..],
            &["--"][..], // no: `--` alone is accepted …
        ] {
            let out = gvnix_applet_api::testing::run::<crate::Pwd>(args, b"");
            if args == ["--"] {
                assert_eq!(out.code, 0, "{args:?}");
                continue;
            }
            assert_eq!(
                out.code,
                1,
                "{args:?}: {:?}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }

    #[test]
    fn help_and_version_print_their_text() {
        let out = gvnix_applet_api::testing::run::<crate::Pwd>(&["--help"], b"");
        assert_eq!(out.code, 0);
        assert_eq!(String::from_utf8_lossy(&out.stdout), HELP);
        let out = gvnix_applet_api::testing::run::<crate::Pwd>(&["--version"], b"");
        assert_eq!(out.code, 0);
        assert!(
            String::from_utf8_lossy(&out.stdout)
                .starts_with("pwd (gvnix, GNU coreutils compatible) 9.4\n")
        );
    }

    /// The order glibc keeps: the bad option comes before `--help`, so the run is the
    /// usage error, not the help (measured 2026-12-07, `pwd -x --help`).
    #[test]
    fn a_bad_option_before_help_is_the_error_and_after_it_is_not() {
        let e = parse(
            &matches_for(&["x", "-q", "--help"]),
            &ctx_for(&["x", "-q", "--help"]),
        )
        .expect_err("-q comes first");
        assert_eq!(e.message, "invalid option -- 'q'");
        assert_eq!(
            p(&["x", "--help", "-q"]).display,
            Some(Display::Help),
            "`--help` comes first: glibc prints and exits"
        );
    }

    #[test]
    fn the_help_after_an_operand_is_the_help() {
        // glibc permutes: `pwd x --help` prints the help, exit 0, and warns about
        // nothing (measured 2026-12-07)
        let a = p(&["x", "--help"]);
        assert_eq!(a.display, Some(Display::Help));
        assert!(a.operands.is_empty());
    }
}
