use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2). `command()` starts from upstream's `uu_app()` for `basenc`
// (`src/uu/basenc/src/basenc.rs` → `base_app()` in `src/uu/base32/src/base_common.rs`), with
// GNU's `long_options` order from `src/basenc.c` (decode, wrap, ignore-garbage, the eight
// GNU types, help, version), the gvnix extras after `--z85` (spec card §2.1), GNU's English
// help text, and GNU 9.4's operand checks:
//   --base64          same as 'base64' program (RFC4648 section 4)
//   --base64url       file- and url-safe base64 (RFC4648 section 5)
//   --base32          same as 'base32' program (RFC4648 section 6)
//   --base32hex       extended hex alphabet base32 (RFC4648 section 7)
//   --base16          hex encoding (RFC4648 section 8)
//   --base2msbf       bit string with most significant bit (msb) first
//   --base2lsbf       bit string with least significant bit (lsb) first
//   --z85             ascii85-like encoding (ZeroMQ spec:32/Z85); ...
//   -d, --decode          decode data
//   -i, --ignore-garbage  when decoding, ignore non-alphabet characters
//   -w, --wrap=COLS       wrap encoded lines after COLS character (default 76).
//                           Use 0 to disable line wrapping
//   --ascii85/--base85/--base58/--base36/--base91  the extras of spec card §2.1
//   FILE                  one operand; `-` or none means the stage input
//
// `-h`/`-V` are clap's automatic flags, which GNU does not have — `basenc -h` is
// `invalid option -- 'h'` — so they are replaced by long-only `--help`/`--version`.
//
// The encoding type is the one thing GNU's option loop does not leave to clap: `basenc.c`
// keeps `base_type = opt` and the **last** type given wins (`--base64 --base32` encodes
// base32, spec card §7.1). clap's flags cannot express that across different arguments, so
// `parse()` reads the type off `ParseCtx.args` the way glibc reads it — left to right,
// glibc's unique-prefix abbreviation matching — after clap has accepted the arguments.

/// What a `--help`/`--version` option asks for. glibc handles both inside the option loop
/// and exits, so nothing after them is looked at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// One of the thirteen encodings, in GNU's order with the extras after `--z85`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Base64,
    Base64Url,
    Base32,
    Base32Hex,
    Base16,
    Base2MsbF,
    Base2LsbF,
    Z85,
    // The gvnix extras (spec card §2.1).
    Ascii85,
    Base85,
    Base58,
    Base36,
    Base91,
}

/// The long name of each encoding, in the order of `Format` — the order `--help` lists them
/// in and the order glibc's `long_options` declares the first eight.
pub const FORMAT_LONGS: [(&str, Format); 13] = [
    ("base64", Format::Base64),
    ("base64url", Format::Base64Url),
    ("base32", Format::Base32),
    ("base32hex", Format::Base32Hex),
    ("base16", Format::Base16),
    ("base2msbf", Format::Base2MsbF),
    ("base2lsbf", Format::Base2LsbF),
    ("z85", Format::Z85),
    ("ascii85", Format::Ascii85),
    ("base85", Format::Base85),
    ("base58", Format::Base58),
    ("base36", Format::Base36),
    ("base91", Format::Base91),
];

impl Format {
    /// The long name, for messages and the manifest. `FORMAT_LONGS` is in the order of
    /// `Format` (above), so the variant's discriminant is its index — no search, no `expect`
    /// (04 §7).
    pub fn long(self) -> &'static str {
        FORMAT_LONGS[self as usize].0
    }

    /// GNU's `isbase` for this format: which bytes a decoder accepts (spec card §7.7 —
    /// newlines are skipped by every decoder, this is the alphabet on top of that).
    pub fn is_alphabet(self, b: u8) -> bool {
        use crate::{base91, bignum, pos85, rfc};
        let table: &[u8] = match self {
            Format::Base64 => rfc::BASE64,
            Format::Base64Url => rfc::BASE64URL,
            Format::Base32 => rfc::BASE32,
            Format::Base32Hex => rfc::BASE32HEX,
            Format::Base16 => rfc::BASE16,
            Format::Base2MsbF | Format::Base2LsbF => rfc::BASE2,
            Format::Z85 => pos85::Z85,
            Format::Ascii85 => pos85::BOXED_ASCII85,
            Format::Base85 => pos85::BASE85,
            Format::Base58 => bignum::BASE58,
            Format::Base36 => bignum::BASE36,
            Format::Base91 => base91::BASE91,
        };
        table.contains(&b) || (self == Format::Base36 && b.is_ascii_uppercase())
    }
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
    /// The column count to wrap at, `0` for none — what the encoders take.
    pub fn columns(&self) -> usize {
        match self {
            Wrap::Default => crate::upstream::base_common::WRAP_DEFAULT,
            Wrap::Off => 0,
            Wrap::Columns(n) => *n,
        }
    }

    /// GNU 9.4 `basenc.c`, `case 'w'`:
    ///
    /// ```c
    ///   strtol_error s_err = xstrtoimax (optarg, nullptr, 10, &w, "");
    ///   if (LONGINT_OVERFLOW < s_err || w < 0)
    ///     error (EXIT_FAILURE, 0, "%s: %s", _("invalid wrap size"), quote (optarg));
    ///   wrap_column = s_err == LONGINT_OVERFLOW || IDX_MAX < w ? 0 : w;
    /// ```
    ///
    /// — `strtol` semantics: leading white space and a `+` are allowed, a `-` or any other
    /// character is not, and the empty string is not a number. A value above `IDX_MAX` (or
    /// overflowing `intmax_t`) turns wrapping off instead of failing, exactly like `-w 0`;
    /// `base64`'s `Wrap::parse` measures the same parse against the pinned binary and NOTES.md
    /// records it, so the code is the same.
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
    pub format: Format,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BasencArgs {
    /// `--help` or `--version`: print and exit 0 (glibc does this inside the option loop).
    Display(Display),
    /// A rejected `-w` value. GNU prints it without the `Try '<prog> --help'` line that the
    /// core adds to a `UsageError`, so it is reported from `run()` — as `base64` and `seq`
    /// report a rejected `-w`/`-f`.
    BadWrap {
        size: OsString,
    },
    Run(Invocation),
}

// upstream: src/uu/base32/src/base_common.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`mod options`) — the same ids and long names for the flags GNU's `basenc` shares, so
// `command()`, `parse()` and the manifest hang off upstream's names. The thirteen encoding
// ids are `basenc`'s own (`src/uu/basenc/src/basenc.rs` declares no arguments; GNU's
// `long_options` is the model, spec card §1.1).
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

/// The encoding flags' help lines, GNU's wording for the first eight and the spec card's
/// for the extras (spec card §2.1: the extras are documented the same way, and §7.9: the
/// 256 KiB limit of `--base58`/`--base36`, in both directions, is documented here).
fn encoding_flags() -> Vec<Arg> {
    use Format::*;
    let lines: [(Format, &str); 13] = [
        (Base64, "same as 'base64' program (RFC4648 section 4)"),
        (Base64Url, "file- and url-safe base64 (RFC4648 section 5)"),
        (Base32, "same as 'base32' program (RFC4648 section 6)"),
        (
            Base32Hex,
            "extended hex alphabet base32 (RFC4648 section 7)",
        ),
        (Base16, "hex encoding (RFC4648 section 8)"),
        (
            Base2MsbF,
            "bit string with most significant bit (msb) first",
        ),
        (
            Base2LsbF,
            "bit string with least significant bit (lsb) first",
        ),
        (
            Z85,
            "ascii85-like encoding (ZeroMQ spec:32/Z85);\n\
             \x20                     when encoding, input length must be a multiple of 4;\n\
             \x20                     when decoding, input length must be a multiple of 5",
        ),
        (
            Ascii85,
            "Adobe Ascii85 (gvnix extension: groups of 4 bytes, `z` for zero groups,\n\
             \x20                   <~ ... ~> frame; decode accepts either form)",
        ),
        (
            Base85,
            "RFC 1924 base85 (gvnix extension; any length, as Git's binary patches)",
        ),
        (
            Base58,
            "Bitcoin base58 (gvnix extension; the whole input is one number, so it is\n\
             \x20                   limited to 256 KiB of number in both directions)",
        ),
        (
            Base36,
            "base36 (gvnix extension; the whole input is one number, so it is limited\n\
             \x20                   to 256 KiB of number in both directions; decode accepts upper case too)",
        ),
        (
            Base91,
            "basE91 (gvnix extension; Henke's reference algorithm, 91 symbols)",
        ),
    ];
    lines
        .into_iter()
        .map(|(f, help)| {
            Arg::new(f.long())
                .long(f.long())
                .action(ArgAction::SetTrue)
                .help(help)
        })
        .collect()
}

// upstream: src/uu/base32/src/base_common.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`base_app`, which `uu_app()` returns). Kept: the ids, the short and long names,
// `infer_long_args(true)`, `--wrap`'s `COLS` value name, the `Append` operand argument used
// to detect the extra operand. Changed: GNU 9.4's English help text instead of
// `uucore::translate!`, GNU's usage line and `--help` trailer with the extras after `--z85`
// (spec card §2), the thirteen encoding flags of `Format`, no `-D` visible alias for `-d`
// (GNU 9.4 answers `invalid option -- 'D'`), `--help`/`--version` as long-only flags, and
// `allow_hyphen_values` on `-w` because glibc reads `-1` as its value.
pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("basenc")
        .about(
            "basenc encode or decode FILE, or standard input, to standard output.\n\n\
             With no FILE, or when FILE is -, read standard input.",
        )
        .after_help(
            "When decoding, the input may contain newlines in addition to the bytes of\n\
             the formal alphabet. Use --ignore-garbage to attempt to recover\n\
             from any other non-alphabet bytes in the encoded stream.",
        )
        .override_usage("basenc [OPTION]... [FILE]")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .args_override_self(true)
        .infer_long_args(true)
        .arg(flag(DECODE, 'd', DECODE, "decode data"))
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
        .arg(flag(
            IGNORE_GARBAGE,
            'i',
            IGNORE_GARBAGE,
            "when decoding, ignore non-alphabet characters",
        ))
        // GNU's `long_options` order: decode, wrap, ignore-garbage, then the types.
        .args(encoding_flags())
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

/// The text of `basenc --help` (stdout, exit 0): clap's rendering of the definition above,
/// which carries every in-scope option including the extras (spec card §2.1, G11).
pub fn help_text() -> String {
    command().render_help().to_string()
}

/// The text of `basenc --version` (stdout, exit 0). GNU prints its package and copyright;
/// gvnix names itself, as the `base64`, `uname`, `sleep` and `echo` applets do.
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Basenc as gvnix_applet_api::AppletImpl>::META)
}

/// glibc's abbreviation matching, for the type scan below: a `--name` token is the type
/// whose long name it names exactly or is a unique prefix of. clap has already rejected an
/// ambiguous one, so more than one match cannot reach `parse()`; if it ever did, the token
/// is ignored rather than guessed.
fn long_name_of(token: &OsStr) -> Option<Format> {
    let t = token.as_encoded_bytes();
    let t = t.strip_prefix(b"--")?;
    if t.is_empty() {
        return None;
    }
    let mut found: Option<Format> = None;
    for &(long, f) in &FORMAT_LONGS {
        if long.as_bytes() == t {
            return Some(f);
        }
        if long.as_bytes().starts_with(t) {
            if found.is_some() {
                return None; // ambiguous: clap would have errored already
            }
            found = Some(f);
        }
    }
    found
}

// upstream: src/uu/base32/src/base_common.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`Config::from`), adapted: the same reads for `-d`, `-i` and the operands, upstream's
// "second operand is an error" check with GNU 9.4's wording, GNU's `-w` parse rather than
// upstream's `parse::<usize>()` (see `Wrap::parse`), and GNU's two checks after the option
// loop in `src/basenc.c` — `missing encoding type` first, then `extra operand %s`. The
// encoding type itself is read off `ParseCtx.args` the way glibc reads it (last wins,
// unique-prefix abbreviations), because clap's flags cannot say which came last.
pub fn parse(m: &clap::ArgMatches, c: &ParseCtx) -> Result<BasencArgs, UsageError> {
    use options::*;
    // glibc walks the options left to right, and api-0.4 gives clap exactly what that walk
    // reaches: everything up to and including a `--help`/`--version`, nothing after it. So
    // the order of the three things that can end the walk is decided by what is visible:
    //   1. a rejected `-w` value. Every `-w` clap sees sits before a `--help`, so
    //      `basenc -w x --help` is the wrap error, while `basenc --help -w x` never shows
    //      clap the `-w` at all and prints the help.
    //   2. `--help`/`--version`.
    //   3. `missing encoding type`, then the extra-operand check (GNU's order in `main()`).
    // A repeated `-w` keeps its last value, but an earlier bad value is still an error —
    // `basenc -w x -w 5` is `invalid wrap size: ‘x’` — which is why `-w` is an `Append`.
    let wraps: Vec<OsString> = m
        .get_many::<OsString>(WRAP)
        .map(|v| v.cloned().collect())
        .unwrap_or_default();
    if let Some(size) = wraps.iter().find(|v| Wrap::parse(v.as_os_str()).is_err()) {
        return Ok(BasencArgs::BadWrap { size: size.clone() });
    }
    for (id, d) in [(HELP, Display::Help), (VERSION, Display::Version)] {
        if m.get_flag(id) {
            return Ok(BasencArgs::Display(d));
        }
    }
    // The encoding type: the last `--<type>` glibc's walk reaches (spec card §7.1). The
    // scan stops at a bare `--`, as glibc's permutation does.
    let mut format: Option<Format> = None;
    for token in &c.args {
        if token == "--" {
            break;
        }
        if let Some(f) = long_name_of(token) {
            format = Some(f);
        }
    }
    let Some(format) = format else {
        // `basenc.c`: error (0, 0, "missing encoding type"); usage (EXIT_FAILURE);
        return Err(UsageError::new("missing encoding type"));
    };
    // GNU 9.4 `basenc.c`, after the option loop: the first operand is taken and only a
    // second one is named:
    //     if (argc - optind > 1)
    //       { error (0, 0, "extra operand %s", quote (argv[optind + 1])); usage (EXIT_FAILURE); }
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
    Ok(BasencArgs::Run(Invocation {
        operands,
        decode: m.get_flag(DECODE),
        ignore_garbage: m.get_flag(IGNORE_GARBAGE),
        wrap: wraps
            .last()
            .map(|v| Wrap::parse(v.as_os_str()).unwrap_or(Wrap::Off))
            .unwrap_or(Wrap::Default),
        format,
    }))
}

/// What the core hands `parse()`: the arguments of this invocation (04 §8). The tests build
/// a `ParseCtx` the way the core does.
#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "basenc".into(),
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
        .try_get_matches_from(std::iter::once("basenc").chain(args.iter().copied()))
        .expect("args")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> BasencArgs {
        parse(&matches_for(args), &ctx_for(args)).expect("parse")
    }

    fn inv(args: &[&str]) -> Invocation {
        match p(args) {
            BasencArgs::Run(i) => i,
            other => panic!("{args:?}: {other:?}"),
        }
    }

    #[test]
    fn defaults_encode_with_the_default_wrap() {
        let i = inv(&["--base64"]);
        assert_eq!(
            i,
            Invocation {
                operands: vec![],
                decode: false,
                ignore_garbage: false,
                wrap: Wrap::Default,
                format: Format::Base64,
            }
        );
        assert_eq!(Wrap::Default.columns(), 76);
    }

    /// Spec card §7.1: the last encoding type given wins, glibc's abbreviation matching
    /// included.
    #[test]
    fn the_last_encoding_type_wins() {
        assert_eq!(inv(&["--base64", "--base32"]).format, Format::Base32);
        assert_eq!(inv(&["--base32", "--base64"]).format, Format::Base64);
        assert_eq!(inv(&["--base64", "--base64"]).format, Format::Base64);
        assert_eq!(inv(&["--z85", "--ascii85"]).format, Format::Ascii85);
        assert_eq!(inv(&["--base36", "--base58"]).format, Format::Base58);
        // Abbreviations, as glibc matches them (clap has accepted them).
        assert_eq!(inv(&["--base32h"]).format, Format::Base32Hex);
        assert_eq!(inv(&["--z8"]).format, Format::Z85);
        assert_eq!(inv(&["--ascii"]).format, Format::Ascii85);
        assert_eq!(inv(&["--base9"]).format, Format::Base91);
        // An ambiguous abbreviation is glibc's "option '--base' is ambiguous", which clap
        // rejects the same way — measured: `--base`, `--base3` and `--bas` all name more
        // than one type.
        for a in ["--base", "--base3", "--bas", "--base2"] {
            assert!(
                command().try_get_matches_from(["basenc", a]).is_err(),
                "{a}: ambiguous"
            );
        }
    }

    /// Spec card §7.1: no encoding type is `missing encoding type`, a usage error.
    #[test]
    fn a_missing_encoding_type_is_a_usage_error() {
        for a in [
            vec![],
            vec!["-d"],
            vec!["-i"],
            vec!["-w", "10"],
            vec!["a"],
            vec!["a", "b"],
            vec!["--", "-"],
        ] {
            let e = parse(&matches_for(&a), &ctx_for(&a)).expect_err("{a:?}");
            assert_eq!(e.message, "missing encoding type", "{a:?}");
        }
        // ... but help and version need no type.
        assert_eq!(p(&["--help"]), BasencArgs::Display(Display::Help));
        assert_eq!(p(&["--version"]), BasencArgs::Display(Display::Version));
        assert_eq!(
            p(&["--help", "--base32"]),
            BasencArgs::Display(Display::Help)
        );
    }

    #[test]
    fn every_flag() {
        assert!(inv(&["--base64", "-d"]).decode);
        assert!(inv(&["--base64", "--decode"]).decode);
        assert!(inv(&["--base64", "-i"]).ignore_garbage);
        assert!(inv(&["--base64", "--ignore-garbage"]).ignore_garbage);
        assert!(inv(&["--base64", "-di"]).decode && inv(&["--base64", "-di"]).ignore_garbage);
        assert!(inv(&["--base64", "-id"]).decode && inv(&["--base64", "-id"]).ignore_garbage);
        assert!(inv(&["--base64", "-d", "-d"]).decode, "repeats are fine");
    }

    #[test]
    fn wrap_values() {
        let w = |a: &[&str]| match p(a) {
            BasencArgs::Run(i) => i.wrap,
            other => panic!("{a:?}: {other:?}"),
        };
        for (a, want) in [
            (vec!["--base64", "-w", "10"], Wrap::Columns(10)),
            (vec!["--base64", "-w10"], Wrap::Columns(10)),
            (vec!["--base64", "-w", "0"], Wrap::Off),
            (vec!["--base64", "--wrap=0"], Wrap::Off),
            (vec!["--base64", "--wrap", "076"], Wrap::Columns(76)),
            (vec!["--base64", "--wrap=+10"], Wrap::Columns(10)),
            (vec!["--base64", "--wrap= 10"], Wrap::Columns(10)),
            (
                vec!["--base64", "-w", "+9223372036854775807"],
                Wrap::Columns(9223372036854775807),
            ),
            // above `IDX_MAX` GNU does not wrap; measured at the boundary
            (vec!["--base64", "-w", "9223372036854775808"], Wrap::Off),
            (
                vec!["--base64", "-w", "999999999999999999999999999999"],
                Wrap::Off,
            ),
            // the last run of a repeated option wins
            (vec!["--base64", "-w", "5", "--wrap=0"], Wrap::Off),
            (vec!["--base64", "--wrap=0", "-w", "7"], Wrap::Columns(7)),
        ] {
            assert_eq!(w(&a), want, "{a:?}");
        }
    }

    /// A bad `-w` is reported from `run`, not as a usage error — and it beats the missing
    /// type, because glibc's loop rejects it before `main()` gets to the type check
    /// (measured: `basenc -w x` alone is `invalid wrap size`).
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
            for pre in [vec![], vec!["--base64"]] {
                let mut a: Vec<&str> = pre.clone();
                a.push(flag);
                a.push(size);
                match p(&a) {
                    BasencArgs::BadWrap { size: got } => {
                        assert_eq!(got, size, "{flag} {size:?}");
                    }
                    other => panic!("{a:?}: {other:?}"),
                }
            }
        }
        // an earlier bad value is the error, even when a good one follows it
        match p(&["--base64", "-w", "x", "-w", "5"]) {
            BasencArgs::BadWrap { size } => assert_eq!(size, "x"),
            other => panic!("{other:?}"),
        }
        // and the help wins over anything it precedes (the core cut those arguments)
        assert_eq!(
            p(&["-w", "x", "--help"]),
            BasencArgs::BadWrap { size: "x".into() }
        );
    }

    #[test]
    fn operands_are_data_after_the_option_marker() {
        assert_eq!(inv(&["--base64", "-"]).operands, vec![OsString::from("-")]);
        assert_eq!(
            inv(&["--base64", "a.txt"]).operands,
            vec![OsString::from("a.txt")]
        );
        assert_eq!(
            inv(&["--base64", "--", "-w"]).operands,
            vec![OsString::from("-w")]
        );
        assert_eq!(inv(&["--base64", "--"]).operands, Vec::<OsString>::new());
        assert_eq!(
            inv(&["--base64", "--", "./-"]).operands,
            vec![OsString::from("./-")]
        );
    }

    /// GNU's order: the missing type is named before an extra operand.
    #[test]
    fn a_second_operand_is_gnu_s_extra_operand() {
        let e = parse(
            &matches_for(&["--base64", "a", "b"]),
            &ctx_for(&["--base64", "a", "b"]),
        )
        .expect_err("extra");
        assert_eq!(e.message, "extra operand ‘b’");
        // GNU names the second one, whatever it is
        let e = parse(
            &matches_for(&["--base64", "a", "-"]),
            &ctx_for(&["--base64", "a", "-"]),
        )
        .expect_err("extra");
        assert_eq!(e.message, "extra operand ‘-’");
        let e = parse(
            &matches_for(&["--base64", "a", "b", "c"]),
            &ctx_for(&["--base64", "a", "b", "c"]),
        )
        .expect_err("extra");
        assert_eq!(e.message, "extra operand ‘b’");
        // ... but only once a type is given: without one, the type is named first.
        let e = parse(&matches_for(&["a", "b"]), &ctx_for(&["a", "b"])).expect_err("missing");
        assert_eq!(e.message, "missing encoding type");
    }

    /// The type scan stops at a bare `--`: everything after it is an operand, never a type.
    #[test]
    fn the_type_scan_stops_at_the_option_marker() {
        // `--base64` before `--` sets the type; `--base32` after it is an operand.
        assert_eq!(inv(&["--base64", "--", "--base32"]).format, Format::Base64);
        assert_eq!(
            inv(&["--base64", "--", "--base32"]).operands,
            vec![OsString::from("--base32")]
        );
    }

    #[test]
    fn long_options_are_abbreviated_as_glibc_does() {
        assert!(inv(&["--base64", "--dec"]).decode);
        assert!(inv(&["--base64", "--ignore"]).ignore_garbage);
        assert_eq!(inv(&["--base64", "--wrap", "4"]).wrap, Wrap::Columns(4));
        assert_eq!(inv(&["--base64", "--w", "4"]).wrap, Wrap::Columns(4));
    }

    /// Every format's alphabet check (spec card §7.7): the bytes each decoder accepts.
    #[test]
    fn alphabets() {
        assert!(Format::Base16.is_alphabet(b'A') && !Format::Base16.is_alphabet(b'a'));
        assert!(
            Format::Base36.is_alphabet(b'Z'),
            "decode accepts upper case"
        );
        assert!(!Format::Base58.is_alphabet(b'0'));
        assert!(!Format::Base58.is_alphabet(b'O'));
        assert!(Format::Z85.is_alphabet(b'=') && Format::Z85.is_alphabet(b'#'));
        assert!(Format::Ascii85.is_alphabet(b'z') && !Format::Ascii85.is_alphabet(b'v'));
        assert!(Format::Base91.is_alphabet(b'"') && !Format::Base91.is_alphabet(b'-'));
        assert!(Format::Base64.is_alphabet(b'/') && Format::Base64Url.is_alphabet(b'_'));
    }
}
