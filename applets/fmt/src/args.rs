use crate::upstream::options;
use gvnix_applet_api::prelude::*;

// The options of GNU coreutils 9.4 `fmt` (spec card §2), from `fmt.c`'s `getopt_long`
// (fmt.c:301-411):
//   -c, --crown-margin      preserve indentation of first two lines
//   -p, --prefix=STRING     reformat only lines beginning with STRING
//   -s, --split-only        split long lines, but do not refill
//   -t, --tagged-paragraph  indentation of first line different from second
//   -u, --uniform-spacing   one space between words, two after sentences
//   -w, --width=WIDTH       maximum line width (default 75)
//   -g, --goal=WIDTH        goal width (default 93% of width)
//   --help, --version
// plus the obsolete `-WIDTH` form, scanned from `argv[1]` only (fmt.c:336-345): `-40` is
// the width 40, `-40w` the invalid width `40w`, but `-s2` and `file -40` are fmt's own
// "invalid option -- N; -WIDTH is recognized only when it is the first option" error.
// The ten digits are valueless option characters (optstring `"0123456789cstuw:p:g:"`),
// declared below as optional-value shorts so the core's option check stops the cluster at
// the first digit; `parse` takes the width text and the digit error from the raw
// arguments (upstream/options.rs), not from `ArgMatches`.
//
// `-h`/`-V` are NOT declared and are refused, as GNU's fmt refuses them; `--help`/
// `--version` are long-only `SetTrue` flags with ids `help`/`version` (04 §2), as fold,
// seq, uname, basename and dirname do. Their text is ours (08 §2).

/// 04 §2: the core treats a `SetTrue` flag with one of these ids as glibc's
/// `--help`/`--version` (it ends option processing), which is what lets `command()`
/// disable clap's automatic `-h`/`-V`.
pub const HELP: &str = "help";
pub const VERSION: &str = "version";

/// What a `--help`/`--version` option asks for. glibc prints it from inside the option
/// loop and exits, so it wins over anything after it — including a bad width *before* it,
/// which `fmt.c` only validates after the loop (fmt.c:378-395).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// Ids for the ten digit option characters (see `command`). They are declared with an
/// optional attached value so the core's option check (`getopt.rs::walk`) breaks the
/// cluster at the first digit instead of running into `-w`'s required argument; the width
/// text and the digit error are read from the raw arguments in `parse`.
const OBS_IDS: [&str; 10] = [
    "obs-0", "obs-1", "obs-2", "obs-3", "obs-4", "obs-5", "obs-6", "obs-7", "obs-8", "obs-9",
];

/// The default `max_width`, from `fmt.c`'s `#define WIDTH 75` (fmt.c:60).
pub const DEFAULT_WIDTH: i64 = 75;

/// The largest `max_width` GNU accepts: `MAXCHARS / 2` = 5000 / 2 = 2500 (fmt.c:381,
/// `xdectoumax (max_width_option, 0, MAXCHARS / 2, …)`).
pub const MAX_WIDTH: i64 = 2500;

/// `LEEWAY`, from `fmt.c`'s `#define LEEWAY 7` (fmt.c:61): the default goal is
/// `max_width * (2 * (100 - LEEWAY) + 1) / 200` = `max_width * 187 / 200` (fmt.c:394).
pub const LEEWAY: i64 = 7;

/// The default goal width for a given `max_width`: `max_width * (2*(100-LEEWAY)+1) / 200`
/// (fmt.c:394), C's truncating integer arithmetic. For the default 75 that is 70.
pub fn default_goal(max_width: i64) -> i64 {
    max_width * (2 * (100 - LEEWAY) + 1) / 200
}

pub mod ids {
    pub const CROWN_MARGIN: &str = "crown-margin";
    pub const PREFIX: &str = "prefix";
    pub const SPLIT_ONLY: &str = "split-only";
    pub const TAGGED_PARAGRAPH: &str = "tagged-paragraph";
    pub const UNIFORM_SPACING: &str = "uniform-spacing";
    pub const WIDTH: &str = "width";
    pub const GOAL: &str = "goal";
    pub const FILE: &str = "FILE";
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FmtOptions {
    pub crown: bool,
    pub split: bool,
    pub tagged: bool,
    pub uniform: bool,
}

#[derive(Clone, Debug)]
pub struct FmtArgs {
    pub opts: FmtOptions,
    /// The `-p` option string as given (before `set_prefix` trims it); empty when there
    /// is no `-p`. `run` hands it to `upstream::fmt::set_prefix`.
    pub prefix: String,
    /// The resolved `max_width` (default 75, at most 2500).
    pub max_width: i64,
    /// The resolved `goal_width` (default 93% of the width, at most `max_width`).
    pub goal_width: i64,
    pub operands: Vec<OsString>,
    /// A width GNU refuses. Reported by `run` (exit 1), not as a usage error: GNU's
    /// message has no `Try 'fmt --help'` line, which the core adds to a `UsageError`.
    /// `None` is the normal case. `fmt.c` validates the widths only *after* its option
    /// loop (fmt.c:378-395), so with `ctx.options_cut` the core's getopt error wins and
    /// this is simply dropped (see `parse`).
    pub bad_width: Option<String>,
    /// `--help`/`--version` requested: print and exit 0, without looking at the operands.
    pub display: Option<Display>,
}

// The option grammar of `fmt.c`'s `main`, declared as clap arguments in GNU's
// `long_options` order (fmt.c:301-313). Adapted from uutils' `uu_app` (uu/fold's pattern)
// and recorded in UPSTREAM.md; the widths and the `-WIDTH`/digit handling are replayed
// from the raw arguments in `parse` (upstream/options.rs).
pub fn command() -> clap::Command {
    clap::Command::new("fmt") // [adapted: `uucore::util_name()` -> the applet name]
        .about("reformat each paragraph in the FILE(s), writing to standard output") // [adapted: translate!("fmt-about") -> English, GNU's help text]
        .override_usage("fmt [-WIDTH] [OPTION]... [FILE]...") // [adapted: GNU's own usage line]
        // [adapted: upstream leaves clap's automatic `-h`/`-V` + `--help`/`--version`. GNU's
        // fmt has only the two long options — `fmt -h` is `invalid option -- 'h'` and
        // `fmt -V` is `invalid option -- 'V'`, both exit 1 — so they are disabled here and
        // declared long-only below, as `seq`/`uname`/`basename` do (04 §2).]
        .disable_help_flag(true)
        .disable_version_flag(true)
        // [adapted: uucore's localized help template] The `-WIDTH` note is GNU's own (its
        // help prints it); it is not a clap argument — the ten digit shorts exist so the
        // option check accepts the form, and `parse` reads the width text from the raw
        // arguments.
        .help_template("{about}\n\nUsage: {usage}\n\nThe option -WIDTH is an abbreviated form of --width=DIGITS.\n\nOptions:\n{options}\n\nWith no FILE, or when FILE is -, read standard input.")
        .infer_long_args(true)
        // [adapted: getopt tolerates a repeated option and the last value wins
        // (`fmt -w 5 -w 3` succeeds in the reference); clap refuses a second `-w`
        // without this. Same allowance the `cat` and `fold` applets make.]
        .args_override_self(true)
        .arg(
            Arg::new(ids::CROWN_MARGIN)
                .long(ids::CROWN_MARGIN)
                .short('c')
                .help("preserve indentation of first two lines")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(ids::PREFIX)
                .long(ids::PREFIX)
                .short('p')
                .help("reformat only lines beginning with STRING, reattaching the prefix to reformatted lines")
                .value_name("STRING")
                .allow_hyphen_values(true)
                .value_parser(value_parser!(String)),
        )
        .arg(
            Arg::new(ids::SPLIT_ONLY)
                .long(ids::SPLIT_ONLY)
                .short('s')
                .help("split long lines, but do not refill")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(ids::TAGGED_PARAGRAPH)
                .long(ids::TAGGED_PARAGRAPH)
                .short('t')
                .help("indentation of first line different from second")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(ids::UNIFORM_SPACING)
                .long(ids::UNIFORM_SPACING)
                .short('u')
                .help("one space between words, two after sentences")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(ids::WIDTH)
                .long(ids::WIDTH)
                .short('w')
                .help("maximum line width (default of 75 columns)")
                .value_name("WIDTH")
                .allow_hyphen_values(true)
                .value_parser(value_parser!(String)),
        )
        .arg(
            Arg::new(ids::GOAL)
                .long(ids::GOAL)
                .short('g')
                .help("goal width (default of 93% of width)")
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
            Arg::new(ids::FILE)
                .hide(true)
                .action(ArgAction::Append)
                .value_parser(value_parser!(OsString)), // [adapted: paths are bytes]
        )
        // [added: fmt's obsolete `-WIDTH` form and its ten digit option characters. The
        // optstring spells the digits without a colon (valueless), but they are declared
        // with an *optional* attached value so the core's option check breaks the cluster
        // at the first digit (`-40w` is the invalid width `40w`, `-s2` is fmt's own digit
        // error — never `option requires an argument -- 'w'`); clap absorbs the rest of the
        // token into the digit, which `parse` ignores (it reads the raw arguments). No
        // `require_equals` and no `INLINE_SHORT_VALUES`: unlike fold, fmt's digits take no
        // glibc optional value, so the raw `-40w` must reach clap whole.]
        .args(OBS_IDS.iter().zip(b'0'..=b'9').map(|(id, d)| {
            Arg::new(*id)
                .short(d as char)
                .num_args(0..=1)
                .default_missing_value("")
                .value_parser(value_parser!(String))
                .hide(true)
        }))
}

pub fn parse(m: &clap::ArgMatches, ctx: &ParseCtx) -> Result<FmtArgs, UsageError> {
    let opts = FmtOptions {
        crown: m.get_flag(ids::CROWN_MARGIN),
        split: m.get_flag(ids::SPLIT_ONLY),
        tagged: m.get_flag(ids::TAGGED_PARAGRAPH),
        uniform: m.get_flag(ids::UNIFORM_SPACING),
    };
    // The prefix: the last `-p` wins, as `set_prefix(optarg)` overwrites the globals each
    // time (fmt.c:383-385); `args_override_self(true)` gives clap's last value. An empty
    // string (no `-p`, or `-p ''`) trims to no prefix at all.
    let prefix: String = m
        .get_one::<String>(ids::PREFIX)
        .cloned()
        .unwrap_or_default();
    let operands: Vec<OsString> = m
        .get_many::<OsString>(ids::FILE)
        .map(|v| v.cloned().collect())
        .unwrap_or_default();

    // The width texts, any `--help`/`--version`, and any digit, replayed in glibc's order
    // (see `upstream::options::option_events` for why this is not read from `ArgMatches`):
    // the last width/goal wins (`-w 4 -30` is 30, `-30 -w 4` is 4 — the obsolete `-WIDTH`
    // form is just another assignment to `max_width_option`), a digit ends the loop with
    // fmt's own error, and `--help`/`--version` prints and exits where it is met.
    let mut width_text: Option<String> = None;
    let mut goal_text: Option<String> = None;
    let mut display = None;
    for ev in options::option_events(&ctx.args) {
        match ev {
            options::Event::Width(text) => width_text = Some(text),
            options::Event::Goal(text) => goal_text = Some(text),
            options::Event::Digit(c) => {
                // fmt.c:355-360, the `default:` case: a digit away from `argv[1]`. This is
                // fmt's own two-line message plus the core's `Try` line, exit 1; it ends
                // the loop, so it is returned (also on a cut: the digit was read before the
                // getopt error that cut here, as GNU read it).
                return Err(UsageError::new(format!(
                    "invalid option -- {c}; -WIDTH is recognized only when it is the first\n\
                     option; use -w N instead"
                )));
            }
            options::Event::Display(help) => {
                display = Some(if help {
                    Display::Help
                } else {
                    Display::Version
                });
                break;
            }
        }
    }

    // The width validation, in `main`'s order after the loop (fmt.c:378-395): `max_width`
    // first (against `MAXCHARS / 2`), then `goal_width` (against the resolved `max_width`);
    // the first bad value is the one GNU reports and the second is never reached (GNU's
    // `xdectoumax` exits on the first). A `--help`/`--version` before a bad value still
    // wins, because glibc prints it from inside the loop and never reaches here.
    let mut max_width = DEFAULT_WIDTH;
    let mut bad_width = None;
    if let Some(wt) = width_text.as_deref() {
        match check_width(wt, MAX_WIDTH) {
            Ok(w) => max_width = w,
            Err(message) => bad_width = Some(message),
        }
    }
    let mut goal_width = 0;
    if bad_width.is_none() {
        match goal_text {
            Some(gt) => match check_width(&gt, max_width) {
                Ok(g) => {
                    goal_width = g;
                    // `-g N` with no `-w` sets the width to N + 10 (fmt.c:390-392).
                    if width_text.is_none() {
                        max_width = g + 10;
                    }
                }
                Err(message) => bad_width = Some(message),
            },
            None => goal_width = default_goal(max_width),
        }
    }

    Ok(FmtArgs {
        opts,
        prefix,
        max_width,
        goal_width,
        operands,
        bad_width,
        display,
    })
}

/// The text of `fmt --help` (stdout, exit 0): clap's rendering of `command()`, whose
/// usage line and option rows follow GNU's. G11 checks that every in-scope option,
/// including the obsolete `-WIDTH`, appears here.
pub fn help_text() -> String {
    command().render_help().to_string()
}

/// The text of `fmt --version` (stdout, exit 0). GNU prints its package and copyright;
/// gvnix names itself, as the `seq`, `uname` and `dirname` applets do.
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Fmt as gvnix_applet_api::AppletImpl>::META)
}

/// GNU's `xdectoumax (text, 0, max, "", "invalid width", 0)` (lib/xdectoumax.c +
/// lib/xdectoint.c) — the accept/reject set and the message forms, measured against the
/// pinned binary:
///
/// | argument | reference |
/// |---|---|
/// | `2501` … `1073741823` (over `max`) | `invalid width: ‘N’: Numerical result out of range` (ERANGE) |
/// | `1073741824` … (over `max`, and over `INT_MAX / 2`) | `invalid width: ‘N’: Value too large for defined data type` (EOVERFLOW) |
/// | `99999999999999999999999` (over `u64`) | `invalid width: ‘N’: Value too large for defined data type` (EOVERFLOW) |
/// | `x`, `40w`, `=40`, `5 `, `-0`, ``, `0x5` | `invalid width: ‘…’` (no errno text) |
/// | ` 5`, `+5`, `05`, `0`, `2500` | accepted (C `strtol`: leading blanks, an explicit `+`) |
///
/// `max` is `MAXCHARS / 2` (2500) for the width and the resolved `max_width` for the goal.
pub fn check_width(text: &str, max: i64) -> Result<i64, String> {
    let illegal = |e: Option<i32>| {
        let mut message = format!("invalid width: {}", quote_arg(text));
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
    // C's `isspace` blanks: `strtol` skips them (lib/c-ctype.h:300).
    let s = text.trim_start_matches([' ', '\t', '\n', '\u{b}', '\u{c}', '\r']);
    // The conversion is unsigned: a leading `-` is refused without an errno text
    // (`fold -w -5` and `fmt -w -0` are rejected the same way).
    if s.starts_with('-') {
        return Err(illegal(None));
    }
    let s = s.strip_prefix('+').unwrap_or(s);
    let digit_end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    let digits = &s[..digit_end];
    let rest = &s[digit_end..];
    if digits.is_empty() {
        // No digits at all (`strtol` consumed nothing): `invalid width: ‘…’`, no errno.
        return Err(illegal(None));
    }
    let value: u64 = match digits.parse() {
        Ok(v) => v,
        // More digits than `u64` holds: `strtol` sets ERANGE, so GNU says EOVERFLOW —
        // unless there is also trailing garbage, which makes it
        // `LONGINT_INVALID_SUFFIX_CHAR_WITH_OVERFLOW` and clears the errno (lib/xdectoint.c).
        Err(_) => {
            if !rest.is_empty() {
                return Err(illegal(None));
            }
            return Err(illegal(Some(75))); // EOVERFLOW
        }
    };
    if !rest.is_empty() {
        // Trailing garbage (`5x`, `5 `, `=40`, `40w`): `invalid width: ‘…’`, no errno.
        return Err(illegal(None));
    }
    if (value as i128) > max as i128 {
        // Out of `[0, max]`: `xdectoumax` reports a range overflow, with EOVERFLOW when
        // the value is over `INT_MAX / 2` and ERANGE otherwise (lib/xdectoint.c:67-72).
        let code = if value > 1_073_741_823 { 75 } else { 34 };
        return Err(illegal(Some(code)));
    }
    Ok(value as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_width_and_goal() {
        assert_eq!(default_goal(75), 70);
        assert_eq!(default_goal(MAX_WIDTH), MAX_WIDTH * 187 / 200);
    }

    #[test]
    fn width_values_are_accepted_and_refused_as_xdectoumax_does() {
        // Measured against the pinned binary.
        assert_eq!(check_width("0", MAX_WIDTH), Ok(0));
        assert_eq!(check_width("2500", MAX_WIDTH), Ok(2500));
        assert_eq!(check_width("0005", MAX_WIDTH), Ok(5));
        assert_eq!(check_width(" 5", MAX_WIDTH), Ok(5));
        assert_eq!(check_width("+5", MAX_WIDTH), Ok(5));
        let err = |w: &str| check_width(w, MAX_WIDTH).unwrap_err();
        assert_eq!(
            err("2501"),
            "invalid width: ‘2501’: Numerical result out of range"
        );
        assert_eq!(
            err("1073741823"),
            "invalid width: ‘1073741823’: Numerical result out of range"
        );
        assert_eq!(
            err("1073741824"),
            "invalid width: ‘1073741824’: Value too large for defined data type"
        );
        assert_eq!(
            err("99999999999999999999999"),
            "invalid width: ‘99999999999999999999999’: Value too large for defined data type"
        );
        for w in [
            "",
            "x",
            "40w",
            "=40",
            "5 ",
            "-0",
            "-5",
            " ",
            "0x5",
            "99999999999999999999999x",
        ] {
            assert_eq!(err(w), format!("invalid width: {}", quote_arg(w)), "{w}");
        }
        // the goal is checked against the resolved width, not 2500
        assert_eq!(check_width("75", 75), Ok(75));
        assert_eq!(
            check_width("76", 75).unwrap_err(),
            "invalid width: ‘76’: Numerical result out of range"
        );
    }
}
