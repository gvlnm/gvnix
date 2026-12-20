//! `paste`' arguments: the option table and `parse` -> [`PasteArgs`].
//!
//! The table starts from upstream `uu_app()` (08 1.1, approach 3), recorded in `UPSTREAM.md`:
//! long options are declared in GNU's `long_options` order (`src/paste.c:71-77`) because the
//! core's ambiguity messages list candidates in declaration order (04 2); `--help`/`--version`
//! are plain flags so `parse` can put the display where the reference's option loop puts it --
//! which is *before* the delimiter-list check, made only after the loop (`src/paste.c:500-506`);
//! `-d` keeps no `default_value`: the reference's default is a TAB (`src/paste.c:454`) and an
//! empty `-d` argument becomes the two characters backslash-zero (`src/paste.c:473`), both done
//! in `parse`; the FILE operands are one positional, and the no-operand case is the reference's
//! `argv[optind] = bad_cast ("-")` (`src/paste.c:496`), which `open_operands` answers.

use crate::upstream::paste::{options, parse_delimiters};
use gvnix_applet_api::prelude::*;
use gvnix_applet_api::{gnu, locale};

/// What `--help`/`--version` asked for (head's and `comm`'s pattern, see above).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

#[derive(Clone, Debug)]
pub struct PasteArgs {
    /// `-s`, `--serial`.
    pub serial: bool,
    /// `-z`, `--zero-terminated`.
    pub zero: bool,
    /// The cycled delimiters: one byte per delimiter; a NUL byte is the reference's
    /// `EMPTY_DELIM` (`src/paste.c:54`): nothing is written for it. Never empty: the
    /// default is a TAB, and `-d ''` answers the empty delimiter exactly as the reference
    /// does (`src/paste.c:473`).
    pub delims: Vec<u8>,
    /// The FILE operands, in order; `-` is the stage input (`open_operands`, 04 4).
    pub operands: Vec<OsString>,
    /// `--help`/`--version`: print and exit 0, whatever the other arguments say.
    pub display: Option<Display>,
}

// A flag with GNU's short and long spelling (`uu_app`'s `ArgAction::SetTrue` arguments).
fn flag(id: &'static str, short: char, long: &'static str, help: &'static str) -> Arg {
    Arg::new(id)
        .short(short)
        .long(long)
        .action(ArgAction::SetTrue)
        .help(help)
}

// upstream: vendor/uutils-coreutils/src/uu/paste/src/paste.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`uu_app`). The adaptations are recorded in UPSTREAM.md: GNU's English help text (the words
// of `src/paste.c:417-450`, which upstream localizes), `--help`/`--version` as flags that
// `parse` turns into `Display` (head's pattern, 04 2), no `default_value` on `-d`, no
// `default_value("-")` on the operands (see above), and the argument order of GNU's
// `long_options`.
pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("paste")
        .version(<crate::Paste as AppletImpl>::META.version)
        .about(
            "Write lines consisting of the sequentially corresponding lines from\n\
             each FILE, separated by TABs, to standard output.",
        )
        .override_usage("paste [OPTION]... [FILE]...")
        // GNU's layout: usage, summary, options (head's template).
        .help_template("{usage-heading} {usage}\n\n{about-with-newline}\n{options}\n{after-help}")
        .infer_long_args(true)
        // GNU lets a later -d override an earlier one (upstream's same note; measured:
        // `paste -d , -d : -s -` separates with ':').
        .args_override_self(true)
        .disable_help_flag(true)
        .disable_version_flag(true)
        // The long options in the order of GNU's long_options array (src/paste.c:71-77).
        .arg(flag(
            SERIAL,
            's',
            SERIAL,
            "paste one file at a time instead of in parallel",
        ))
        .arg(
            Arg::new(DELIMITER)
                .long(DELIMITER)
                .short('d')
                .help("reuse characters from LIST instead of TABs")
                .value_name("LIST")
                // glibc takes the next word as a `-d` value even when it starts with '-'
                // (measured: `paste -d -x f1 f2` separates with '-').
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString)),
        )
        .arg(flag(
            ZERO_TERMINATED,
            'z',
            ZERO_TERMINATED,
            "line delimiter is NUL, not newline",
        ))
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
                .num_args(0..)
                .value_parser(value_parser!(OsString)),
        )
}

/// The `--help` text (the same rendering clap produced for the `ArgAction::Help` it
/// replaces; head's and `comm`'s pattern).
pub fn help_text() -> String {
    let mut t = command().render_help().to_string();
    if !t.ends_with("\n") {
        t.push('\n');
    }
    t
}

/// The `--version` text, from `command()`'s `name`/`version` -- the core sets the same
/// pair, so this is what clap's `ArgAction::Version` printed.
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Paste as gvnix_applet_api::AppletImpl>::META)
}

/// The argument in the reference's one fatal value error is quoted c-maybe on the
/// RAW bytes (`src/paste.c:505-506`: `quotearg_n_style_colon (0, c_maybe_quoting_style,
/// delim_arg)`; the comment at `src/paste.c:502-503` says why *not* `quote()`'s style:
/// it would double the displayed backslashes, making the diagnostic look bogus).
/// The core's gnulib port, api-0.71 — the same one `ls` and `stat` use — by the run's
/// codeset: bare when every byte is printable (a lone `\`, `_\`, an emoji in a UTF-8
/// run), C-quoted otherwise (`a`+TAB+`\` prints `"a\t\\"`). Measured with
/// `cargo xtask gnu-run paste -- -d <arg> x1`.
fn quote_delim_arg(arg: &[u8]) -> String {
    let q = gnu::quotearg(
        arg,
        gnu::QuotingStyle::CMaybe,
        b":",
        locale::Codeset::current(),
    );
    // c-maybe escapes what is not printable, so this is text (the core's `quote_name`
    // ends the same way since api-0.71).
    String::from_utf8_lossy(&q).into_owned() // lint: allow(lossy) display only
}

/// Which display option the loop reached (at most one: the core cuts at the first, 04 2).
fn display(m: &clap::ArgMatches) -> Option<Display> {
    if m.get_flag(options::HELP) {
        Some(Display::Help)
    } else if m.get_flag(options::VERSION) {
        Some(Display::Version)
    } else {
        None
    }
}

pub fn parse(m: &clap::ArgMatches, c: &ParseCtx) -> Result<PasteArgs, UsageError> {
    let _ = c;
    let show = display(m);
    let raw: Vec<u8> = match m.get_one::<OsString>(options::DELIMITER) {
        None => b"\t".to_vec(),
        Some(a) => {
            let mut v = a.as_encoded_bytes().to_vec();
            // `optarg[0] == '\0' ? "\\0" : optarg` -- src/paste.c:473.
            if v.is_empty() {
                v = b"\\0".to_vec();
            }
            v
        }
    };
    // The reference validates the list only after the whole option loop, so a
    // `--help`/`--version` the core's cut reaches wins over it, and the failure is
    // `error (EXIT_FAILURE, 0, ...)` -- one message, no "Try" line, exit 1: a
    // `UsageError::fatal`, not a plain usage error.
    let (delims, trailing_backslash) = if show.is_some() {
        (b"\t".to_vec(), false)
    } else {
        parse_delimiters(raw.as_slice())
    };
    if trailing_backslash {
        return Err(UsageError::fatal(
            format!(
                "delimiter list ends with an unescaped backslash: {}",
                quote_delim_arg(raw.as_slice()),
            ),
            1,
        ));
    }
    Ok(PasteArgs {
        serial: m.get_flag(options::SERIAL),
        zero: m.get_flag(options::ZERO_TERMINATED),
        delims,
        operands: m
            .get_many::<OsString>(options::OPERANDS)
            .map(|v| v.cloned().collect())
            .unwrap_or_default(),
        display: show,
    })
}

/// The matches and the context for a unit test: the same arguments `parse` would get
/// from the dispatcher (comm's `matches_for`).
#[cfg(test)]
pub fn matches_for(args: &[&str]) -> (clap::ArgMatches, ParseCtx) {
    let argv: Vec<OsString> = std::iter::once("paste".into())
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
pub fn p(args: &[&str]) -> Result<PasteArgs, UsageError> {
    let (m, ctx) = matches_for(args);
    parse(&m, &ctx)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(args: &[&str]) -> PasteArgs {
        p(args).expect("parse")
    }

    #[test]
    fn defaults_are_the_reference_ones() {
        let c = a(&[]);
        assert!(
            c.operands.is_empty(),
            "no operands: the reference appends '-' (src/paste.c:496)"
        );
        assert_eq!(c.delims, b"\t".to_vec());
        assert!(!c.serial);
        assert!(!c.zero);
        assert_eq!(c.display, None);
    }

    #[test]
    fn the_serial_and_zero_flags_alone_clustered_and_abbreviated() {
        assert!(a(&["-s", "x"]).serial);
        assert!(a(&["--serial", "x"]).serial);
        assert!(
            a(&["--se", "x"]).serial,
            "abbreviated, as the reference infers"
        );
        assert!(a(&["-z", "x"]).zero);
        assert!(a(&["--zero-terminated", "x"]).zero);
        assert!(a(&["--ze", "x"]).zero);
        // Clustered, with a value option taking the rest of the cluster.
        let c = a(&["-sd,"]);
        assert!(c.serial);
        assert_eq!(c.delims, b",".to_vec());
        let c = a(&["-z", "-s", "-d", ",;"]);
        assert!(c.zero && c.serial);
        assert_eq!(c.delims, b",;".to_vec());
        // Options after an operand: GNU's parser permutes (the optstring has no '+').
        assert!(a(&["x", "-z"]).zero);
        assert_eq!(a(&["x", "-d", ","]).delims, b",".to_vec());
    }

    #[test]
    fn the_delimiter_in_every_spelling_glibc_allows() {
        assert_eq!(a(&["-d", ","]).delims, b",".to_vec());
        assert_eq!(a(&["-d,"]).delims, b",".to_vec());
        assert_eq!(a(&["--delimiters=,"]).delims, b",".to_vec());
        assert_eq!(a(&["--delimiters", ","]).delims, b",".to_vec());
        assert_eq!(a(&["--del=,"]).delims, b",".to_vec());
        // A hyphen-leading value is the value, not an option (measured with the reference).
        let c = a(&["-d", "-x", "f1", "f2"]);
        assert_eq!(c.delims, b"-x".to_vec());
        assert_eq!(c.operands, vec![OsString::from("f1"), OsString::from("f2")]);
        // A later -d wins (measured: `paste -d , -d : -s -` uses ':').
        assert_eq!(a(&["-d", ",", "-d", ":"]).delims, b":".to_vec());
    }

    #[test]
    fn the_empty_delimiter_list_is_the_nul_byte() {
        // `optarg[0] == '\0' ? "\\0" : optarg` (src/paste.c:473); pitfall 3 of the card.
        assert_eq!(a(&["-d", ""]).delims, vec![0]);
        assert_eq!(a(&["-d", r"\0z"]).delims, vec![0, b'z']);
    }

    #[test]
    fn multibyte_delimiters_are_their_bytes_not_their_characters() {
        // Measured: `paste -d '💣' f1 f2` separates every pair with the byte 0xF0
        // (the reference's `collapse_escapes` walks chars); upstream takes the character
        // whole — see UPSTREAM.md, "Upstream bugs found".
        let arg = "💣";
        assert_eq!(a(&["-d", arg]).delims, arg.as_bytes().to_vec());
    }

    #[test]
    fn an_unescaped_trailing_backslash_is_the_reference_fatal_error() {
        for arg in [r"\", r"\\\", r"_\"] {
            let e = p(&["-d", arg]).expect_err("usage error");
            assert_eq!(e.code, Some(1), "exit 1 (src/paste.c:500-506)");
            assert!(!e.hint, "no Try line");
            assert_eq!(
                e.message,
                format!("delimiter list ends with an unescaped backslash: {}", arg)
            );
        }
        // `\\` is one escaped backslash: not an error.
        assert!(p(&["-d", r"\\"]).is_ok());
    }

    #[test]
    fn help_and_version_beat_the_delimiter_check() {
        // The reference validates the list only after the option loop, so both orders
        // reach the help (measured: `paste -d '\' --help`).
        let c = a(&["--help"]);
        assert_eq!(c.display, Some(Display::Help));
        let c = a(&[r"-d\", "--help"]);
        assert_eq!(c.display, Some(Display::Help));
        let c = a(&["--version", "x"]);
        assert_eq!(c.display, Some(Display::Version));
    }

    #[test]
    fn operands_are_kept_as_given() {
        let c = a(&["-d", ",", "f1", "-", "f 2"]);
        assert_eq!(
            c.operands,
            vec![
                OsString::from("f1"),
                OsString::from("-"),
                OsString::from("f 2"),
            ]
        );
        // `--` ends the options: a `-d,x` after it is an operand.
        let c = a(&["--", "-d,x"]);
        assert_eq!(c.delims, b"\t".to_vec());
        assert_eq!(c.operands, vec![OsString::from("-d,x")]);
    }

    #[test]
    fn quoting_of_the_bad_argument_follows_the_reference() {
        // Measured (see `quote_delim_arg` above).
        assert_eq!(quote_delim_arg(b"\\"), "\\");
        assert_eq!(quote_delim_arg(b"_\\"), "_\\");
        let arg = "💣\\";
        assert_eq!(quote_delim_arg(arg.as_bytes()), arg);
        assert_eq!(quote_delim_arg(b"a\t\\"), "\"a\\t\\\\\"");
        assert_eq!(quote_delim_arg(b"a\n\\"), "\"a\\n\\\\\"");
    }
}
