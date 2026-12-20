use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2). `command()` starts from upstream's `base_app()`, which is
// what `uu_app()` returns (`src/uu/base32/src/base32.rs` is 20 lines and delegates to
// `src/uu/base32/src/base_common.rs`), with GNU's `--help` text and GNU 9.4's operand
// check (upstream reports the extra operand too, but with its own wording):
//   -d, --decode          decode data
//   -i, --ignore-garbage  when decoding, ignore non-alphabet characters
//   -w, --wrap=COLS       wrap encoded lines after COLS character (default 76).
//                           Use 0 to disable line wrapping
//   FILE                  one operand; `-` or none means the stage input
//
// GNU's `long_options` in `src/basenc.c` are decode, ignore-garbage, wrap, help, version,
// so they are declared in that order (04 §2: the core's ambiguity wording follows it).
// `-h`/`-V` are clap's automatic flags, which GNU does not have — `base32 -h` is
// `invalid option -- 'h'` — so they are replaced by long-only `--help`/`--version`.
//
// `-w` is the one option whose value GNU reads as a number, and the number has three
// outcomes (see `Wrap::parse` and NOTES.md): a rejected string, a column count, and a
// count so large that GNU turns wrapping off instead of complaining.

/// What a `--help`/`--version` option asks for. glibc handles both inside the option loop
/// and exits, so nothing after them is looked at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// The `-w`/`--wrap` column count, as GNU's parse leaves it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wrap {
    /// No `-w` at all: 76 columns (upstream's `WRAP_DEFAULT`).
    Default,
    /// `-w 0`, or a count above `IDX_MAX`: GNU emits no line breaks and no final newline.
    Off,
    Columns(usize),
}

impl Wrap {
    /// The column count to wrap at, `0` for none — what `upstream::base_common::Encoder`
    /// takes.
    pub fn columns(&self) -> usize {
        match self {
            Wrap::Default => crate::upstream::base_common::WRAP_DEFAULT,
            Wrap::Off => 0,
            Wrap::Columns(n) => *n,
        }
    }

    /// GNU 9.4 `basenc.c`:
    ///
    /// ```c
    ///   max_column_width = xdectotmax (optarg, 0, IDX_MAX, "", _("invalid wrap size"), 0);
    /// ```
    ///
    /// — which is `xstrtoumax` with `SUFFIX_INVALID` off, so: leading white space and a `+`
    /// are allowed (`strtol`), a `-` or any other character is not, and the empty string is
    /// not a number. All three of those are measured against the pinned binary; so is the
    /// last case, which is why this returns `Off` rather than an error above `INT64_MAX`:
    /// `-w 9223372036854775807` wraps (and ends with a newline) while
    /// `-w 9223372036854775808` does not wrap at all, exactly like `-w 0`. A count of 0 is
    /// the same, so both become `Off`.
    fn parse(s: &OsStr) -> Result<Wrap, ()> {
        let b = s.as_encoded_bytes();
        let mut i = 0usize;
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < b.len() && b[i] == b'+' {
            i += 1;
        }
        let digits = &b[i..];
        if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
            return Err(());
        }
        // Accumulate saturated: the value may be far past `usize`, and nothing may cost
        // memory in proportion to it (08 §2).
        let mut n: u128 = 0;
        for d in digits {
            n = n.saturating_mul(10).saturating_add(u128::from(d - b'0'));
            if n > i64::MAX as u128 {
                return Ok(Wrap::Off);
            }
        }
        let n = n as usize;
        Ok(if n == 0 { Wrap::Off } else { Wrap::Columns(n) })
    }
}

/// A run that reads its input and encodes or decodes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invocation {
    pub operands: Vec<OsString>,
    pub decode: bool,
    pub ignore_garbage: bool,
    pub wrap: Wrap,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Base32Args {
    /// `--help` or `--version`: print and exit 0 (glibc does this inside the option loop).
    Display(Display),
    /// A rejected `-w` value. GNU prints it without the `Try '<prog> --help'` line that the
    /// core adds to a `UsageError`, so it is reported from `run()` — as `seq` reports a
    /// rejected `-f` (see `seq` NOTES, "Two failure reports are not `UsageError`s").
    BadWrap {
        size: OsString,
    },
    Run(Invocation),
}

// upstream: src/uu/base32/src/base_common.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`mod options`) — the same ids and long names, so `command()`, `parse()` and the manifest
// hang off upstream's names.
mod options {
    pub const DECODE: &str = crate::upstream::base_common::options::DECODE;
    pub const IGNORE_GARBAGE: &str = crate::upstream::base_common::options::IGNORE_GARBAGE;
    pub const WRAP: &str = crate::upstream::base_common::options::WRAP;
    pub const FILE: &str = crate::upstream::base_common::options::FILE;
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

/// A `SetTrue` flag in GNU's wording.
fn flag(id: &'static str, short: char, long: &'static str, help: &'static str) -> Arg {
    Arg::new(id)
        .short(short)
        .long(long)
        .action(ArgAction::SetTrue)
        .help(help)
}

// upstream: src/uu/base32/src/base_common.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`base_app`, which `uu_app()` returns). Kept: the ids, the short and long names,
// `infer_long_args(true)`, `--wrap`'s `COLS` value name, the `Append` operand argument used
// to detect the extra operand. Changed: GNU 9.4's English help text instead of
// `uucore::translate!`, GNU's usage line and `--help` trailer, no `-D` visible alias for
// `-d` (GNU 9.4 answers `invalid option -- 'D'`), `--help`/`--version` as long-only flags,
// and `allow_hyphen_values` on `-w` because glibc reads `-1` as its value.
pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("base32")
        .about(
            "Base32 encode or decode FILE, or standard input, to standard output.\n\n\
             With no FILE, or when FILE is -, read standard input.",
        )
        .after_help(
            "The data are encoded as described for the base32 alphabet in RFC 4648.\n\
             When decoding, the input may contain newlines in addition to the bytes of\n\
             the formal base32 alphabet. Use --ignore-garbage to attempt to recover\n\
             from any other non-alphabet bytes in the encoded stream.",
        )
        .override_usage("base32 [OPTION]... [FILE]")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .args_override_self(true)
        .infer_long_args(true)
        .arg(flag(DECODE, 'd', DECODE, "decode data"))
        .arg(flag(
            IGNORE_GARBAGE,
            'i',
            IGNORE_GARBAGE,
            "when decoding, ignore non-alphabet characters",
        ))
        .arg(
            Arg::new(WRAP)
                .short('w')
                .long(WRAP)
                .value_name("COLS")
                .action(ArgAction::Append)
                .num_args(1)
                .value_parser(value_parser!(OsString))
                .allow_hyphen_values(true)
                .help(concat!(
                    "wrap encoded lines after COLS character (default 76).\n",
                    "                        Use 0 to disable line wrapping"
                )),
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
        // "multiple" operands are what the extra-operand check below reads.
        .arg(
            Arg::new(FILE)
                .index(1)
                .action(ArgAction::Append)
                .value_parser(value_parser!(OsString)),
        )
}

/// The text of `base32 --help` (stdout, exit 0): clap's rendering of the definition above,
/// which carries every in-scope option (G11).
pub fn help_text() -> String {
    command().render_help().to_string()
}

/// The text of `base32 --version` (stdout, exit 0). GNU prints its package and copyright;
/// gvnix names itself, as the `uname`, `sleep` and `echo` applets do.
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Base32 as gvnix_applet_api::AppletImpl>::META)
}

// upstream: src/uu/base32/src/base_common.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`Config::from`), adapted: the same reads for `-d`, `-i` and the operands, upstream's
// "second operand is an error" check with GNU 9.4's wording, and GNU's `-w` parse rather
// than upstream's `parse::<usize>()` (see `Wrap::parse`).
pub fn parse(m: &clap::ArgMatches, _: &ParseCtx) -> Result<Base32Args, UsageError> {
    use options::*;
    // glibc walks the options left to right, and api-0.4 gives clap exactly what that walk
    // reaches: everything up to and including a `--help`/`--version`, nothing after it. So
    // the order of the three things that can end the walk is decided by what is visible:
    //   1. a rejected `-w` value. Every `-w` clap sees sits before a `--help`, so
    //      `base32 -w x --help` is the wrap error, while `base32 --help -w x` never shows
    //      clap the `-w` at all and prints the help.
    //   2. `--help`/`--version`.
    //   3. nothing: run.
    // A repeated `-w` keeps its last value, but an earlier bad value is still an error —
    // `base32 -w x -w 5` is `invalid wrap size: ‘x’` — which is why `-w` is an `Append`.
    let wraps: Vec<OsString> = m
        .get_many::<OsString>(WRAP)
        .map(|v| v.cloned().collect())
        .unwrap_or_default();
    if let Some(size) = wraps.iter().find(|v| Wrap::parse(v.as_os_str()).is_err()) {
        return Ok(Base32Args::BadWrap { size: size.clone() });
    }
    for (id, d) in [(HELP, Display::Help), (VERSION, Display::Version)] {
        if m.get_flag(id) {
            return Ok(Base32Args::Display(d));
        }
    }
    // GNU 9.4 `basenc.c`, after the option loop: the first operand is taken and only a
    // second one is named:
    //     if (optind + 1 < argc) { error (0, 0, "extra operand %s", quote (argv[optind + 1]));
    //                              usage (EXIT_FAILURE); }
    let operands: Vec<OsString> = m
        .get_many::<OsString>(FILE)
        .into_iter()
        .flatten()
        .cloned()
        .collect();
    if let Some(extra) = operands.get(1) {
        return Err(UsageError::new(format!(
            "extra operand {}",
            quote_name(extra, QuoteStyle::Locale)
        )));
    }
    Ok(Base32Args::Run(Invocation {
        operands,
        decode: m.get_flag(DECODE),
        ignore_garbage: m.get_flag(IGNORE_GARBAGE),
        wrap: wraps
            .last()
            .map(|v| Wrap::parse(v.as_os_str()).unwrap_or(Wrap::Off))
            .unwrap_or(Wrap::Default),
    }))
}

/// What the core hands `parse()`: the arguments of this invocation (04 §8). The tests build
/// a `ParseCtx` the way the core does.
#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "base32".into(),
        args: args.iter().map(OsString::from).collect(),
        ..Default::default()
    }
}

/// The matches the core would hand `parse()` for a vector it accepts — its option check
/// first, then clap (04 §2). Vectors the core *rejects* are not reachable this way, so the
/// usage errors they produce are tested through `gvnix_applet_api::testing::run`, which runs
/// the check.
#[cfg(test)]
pub(crate) fn matches_for(args: &[&str]) -> ArgMatches {
    command()
        .try_get_matches_from(std::iter::once("base32").chain(args.iter().copied()))
        .expect("args")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> Base32Args {
        parse(&matches_for(args), &ctx_for(args)).expect("parse")
    }

    fn inv(args: &[&str]) -> Invocation {
        match p(args) {
            Base32Args::Run(i) => i,
            other => panic!("{args:?}: {other:?}"),
        }
    }

    #[test]
    fn defaults_encode_with_the_default_wrap() {
        let i = inv(&[]);
        assert_eq!(
            i,
            Invocation {
                operands: vec![],
                decode: false,
                ignore_garbage: false,
                wrap: Wrap::Default,
            }
        );
        assert_eq!(Wrap::Default.columns(), 76);
        assert!(!i.decode);
    }

    #[test]
    fn every_flag() {
        assert!(inv(&["-d"]).decode);
        assert!(inv(&["--decode"]).decode);
        assert!(inv(&["-i"]).ignore_garbage);
        assert!(inv(&["--ignore-garbage"]).ignore_garbage);
        assert!(inv(&["-di"]).decode && inv(&["-di"]).ignore_garbage);
        assert!(inv(&["-id"]).decode && inv(&["-id"]).ignore_garbage);
        assert!(inv(&["-d", "-d"]).decode, "repeats are fine");
        // `-i` is not a separate mode: it only changes decoding (GNU ignores it otherwise)
        assert!(!inv(&["-i"]).decode);
    }

    #[test]
    fn wrap_values() {
        let w = |a: &[&str]| match p(a) {
            Base32Args::Run(i) => i.wrap,
            other => panic!("{a:?}: {other:?}"),
        };
        for (a, want) in [
            (vec!["-w", "10"], Wrap::Columns(10)),
            (vec!["-w10"], Wrap::Columns(10)),
            (vec!["-w", "0"], Wrap::Off),
            (vec!["--wrap=0"], Wrap::Off),
            (vec!["--wrap", "076"], Wrap::Columns(76)),
            (vec!["--wrap=+10"], Wrap::Columns(10)),
            (vec!["--wrap= 10"], Wrap::Columns(10)),
            (
                vec!["-w", "+9223372036854775807"],
                Wrap::Columns(9223372036854775807),
            ),
            // above `IDX_MAX` GNU does not wrap; measured at the boundary
            (vec!["-w", "9223372036854775808"], Wrap::Off),
            (vec!["-w", "999999999999999999999999999999"], Wrap::Off),
            // the last run of a repeated option wins
            (vec!["-w", "5", "--wrap=0"], Wrap::Off),
            (vec!["--wrap=0", "-w", "7"], Wrap::Columns(7)),
        ] {
            assert_eq!(w(&a), want, "{a:?}");
        }
    }

    #[test]
    fn a_bad_wrap_value_is_reported_from_run_not_as_a_usage_error() {
        for (flag, size) in [
            ("-w", "x"),
            ("-w", ""),
            ("-w", "-1"),
            ("-w", "10x"),
            ("-w", "1_0"),
            ("-w", "0x10"),
            ("-w", "1e3"),
            ("--wrap=", ""),
            ("--wrap=1e3", "1e3"),
        ] {
            match p(&[flag, size]) {
                Base32Args::BadWrap { size: got } => {
                    assert_eq!(got, size, "{flag} {size:?}");
                }
                other => panic!("{flag} {size:?}: {other:?}"),
            }
        }
    }

    #[test]
    fn operands_are_data_after_the_option_marker() {
        assert_eq!(inv(&["-"]).operands, vec![OsString::from("-")]);
        assert_eq!(inv(&["a.txt"]).operands, vec![OsString::from("a.txt")]);
        assert_eq!(inv(&["--", "-w"]).operands, vec![OsString::from("-w")]);
        assert_eq!(inv(&["--"]).operands, Vec::<OsString>::new());
        assert_eq!(inv(&["--", "./-"]).operands, vec![OsString::from("./-")]);
    }

    #[test]
    fn a_second_operand_is_gnu_s_extra_operand() {
        let e = parse(&matches_for(&["a", "b"]), &ctx_for(&["a", "b"])).expect_err("extra");
        assert_eq!(e.message, "extra operand ‘b’");
        // GNU names the second one, whatever it is
        let e = parse(&matches_for(&["a", "-"]), &ctx_for(&["a", "-"])).expect_err("extra");
        assert_eq!(e.message, "extra operand ‘-’");
        let e =
            parse(&matches_for(&["a", "b", "c"]), &ctx_for(&["a", "b", "c"])).expect_err("extra");
        assert_eq!(e.message, "extra operand ‘b’");
    }

    /// The order inside one invocation. The core truncates what it hands clap at a
    /// `--help`/`--version` (04 §2), so `base32 --help -w x` reaches `parse()` with no `-w`
    /// at all; what `parse()` does decide is that a `-w` it is *given* came first.
    #[test]
    fn option_order_follows_argv() {
        assert!(matches!(
            p(&["-w", "x", "a", "b"]),
            Base32Args::BadWrap { .. }
        ));
        assert!(matches!(
            p(&["a", "b", "-w", "x"]),
            Base32Args::BadWrap { .. }
        ));
        assert!(matches!(
            p(&["-w", "x", "--help"]),
            Base32Args::BadWrap { .. }
        ));
        assert!(matches!(
            p(&["-w", "x", "--version"]),
            Base32Args::BadWrap { .. }
        ));
        // an earlier bad value is the error, even when a good one follows it
        match p(&["-w", "x", "-w", "5"]) {
            Base32Args::BadWrap { size } => assert_eq!(size, "x"),
            other => panic!("{other:?}"),
        }
        // and the help wins over anything it precedes (the core cut those arguments)
        assert_eq!(p(&["--help"]), Base32Args::Display(Display::Help));
        assert_eq!(
            p(&["--version", "a", "b"]),
            Base32Args::Display(Display::Version)
        );
        assert_eq!(
            p(&["--he"]),
            Base32Args::Display(Display::Help),
            "abbreviated, as glibc matches it"
        );
        assert_eq!(
            p(&["--ver"]),
            Base32Args::Display(Display::Version),
            "abbreviated, as glibc matches it"
        );
        assert_eq!(
            p(&["-w", "5", "--help"]),
            Base32Args::Display(Display::Help)
        );
    }

    #[test]
    fn long_options_are_abbreviated_as_glibc_does() {
        assert!(inv(&["--dec"]).decode);
        assert!(inv(&["--ignore"]).ignore_garbage);
        assert_eq!(inv(&["--wrap", "4"]).wrap, Wrap::Columns(4));
        assert_eq!(inv(&["--w", "4"]).wrap, Wrap::Columns(4));
    }
}
