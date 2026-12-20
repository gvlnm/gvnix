//! `stat`'s arguments: `command()` from upstream's `uu_app()` (08 §1.1 approach 3) with
//! GNU 9.4's `long_options` order (stat.c:213-222), and `parse()` → `StatArgs`.

use crate::quote::Quoted;
use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2):
//   -L, --dereference       follow links
//   -f, --file-system       file-system status (Linux)
//   -c, --format=FORMAT     a format instead of the default, with a newline after each
//       --printf=FORMAT     the same, with `\` escapes and no trailing newline
//   -t, --terse             the terse default format
//   format directives       %n %N %s %b %B %f %F %a %A %u %U %g %G %h %i %d %D %x %X %y %Y
//                           %z %Z %w %W %o %t %T %m (%C is out of scope, §3)
// Out of scope (§3, kept in `--help` and refused by `parse()`): %C, --cached.

/// gnulib's `--quoting-style` names (`quoting_style_args`, lib/quotearg.c:77-89), which
/// `stat` reads from `QUOTING_STYLE` for `%N`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quoting {
    Literal,
    Shell,
    ShellAlways,
    ShellEscape,
    ShellEscapeAlways,
    C,
    CMaybe,
    Escape,
    Locale,
    CLocale,
}

/// `quoting_style_args` in order; `stat` matches it with `ARGMATCH`, which also accepts an
/// unambiguous abbreviation of each name.
const QUOTING_STYLE_ARGS: &[&str] = &[
    "literal",
    "shell",
    "shell-always",
    "shell-escape",
    "shell-escape-always",
    "c",
    "c-maybe",
    "escape",
    "locale",
    "clocale",
];

impl Quoting {
    /// The style at index `i` of `quoting_style_args` (`quoting_style_vals`).
    fn from_index(i: usize) -> Quoting {
        match i {
            0 => Quoting::Literal,
            1 => Quoting::Shell,
            2 => Quoting::ShellAlways,
            3 => Quoting::ShellEscape,
            4 => Quoting::ShellEscapeAlways,
            5 => Quoting::C,
            6 => Quoting::CMaybe,
            7 => Quoting::Escape,
            8 => Quoting::Locale,
            _ => Quoting::CLocale,
        }
    }

    /// gnulib `ARGMATCH (q_style, quoting_style_args, quoting_style_vals)` (argmatch.c):
    /// an exact name first, then an unambiguous prefix.
    fn argmatch(name: &str) -> Option<Quoting> {
        if name.is_empty() {
            return None;
        }
        if let Some(q) = QUOTING_STYLE_ARGS
            .iter()
            .position(|a| *a == name)
            .map(Quoting::from_index)
        {
            return Some(q);
        }
        let hits: Vec<Quoting> = QUOTING_STYLE_ARGS
            .iter()
            .filter(|a| a.starts_with(name))
            .map(|a| {
                Quoting::from_index(QUOTING_STYLE_ARGS.iter().position(|x| x == a).unwrap_or(0))
            })
            .collect();
        if hits.len() == 1 { Some(hits[0]) } else { None }
    }
}

/// Which of the two exiting options was given. GNU answers from inside its option loop
/// (`--help` → `usage (EXIT_SUCCESS)`, `--version` → `version_etc`), so neither an
/// unknown directive nor a missing operand is reported when one of them is present.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

#[derive(Clone, Debug)]
pub struct StatArgs {
    /// `-L, --dereference`.
    pub dereference: bool,
    /// `-f, --file-system`.
    pub file_system: bool,
    /// `-t, --terse`.
    pub terse: bool,
    /// Which of `--help`/`--version` was asked for, if any. GNU prints its text from
    /// inside the option loop and exits (`case_GETOPT_HELP_CHAR`/`case_GETOPT_VERSION_CHAR`
    /// at stat.c:1944-1946, before the `missing operand` check at 1953-1956).
    pub display: Option<Display>,
    /// The format the user gave with `-c`/`--format`, as bytes (GNU scans bytes).
    pub format: Option<Vec<u8>>,
    /// `--printf`: escapes are interpreted and no newline follows the format.
    pub use_printf: bool,
    /// The quoting style of `%N`. `None` whenever `%N` is not in the format at hand: the
    /// built-in formats and a user format without `%N` both leave gnulib's default,
    /// (`DEFAULT_QUOTING_STYLE`, lib/quotearg.h:268, is never changed for them: GNU calls
    /// `getenv_quoting_style` only `if (format)` and when the format contains `%N`,
    /// stat.c:1958-1960).
    pub quoting: Option<Quoting>,
    /// Whether the run's locale has the typographic quotation marks (see
    /// [`locale_has_typographic_quotes`]).
    pub locale_typographic: bool,
    /// Warnings to write before any output (`QUOTING_STYLE`, …).
    pub warnings: Vec<String>,
    /// The zone GNU's `human_time` uses (`%x %y %z %w`): `ctx.tz()` (api-0.92), so a zone
    /// name in `TZ` is the zone, and an unset `TZ` is `/etc/localtime` as glibc's is.
    pub tz: Tz,
    pub operands: Vec<OsString>,
}

pub fn command() -> clap::Command {
    // upstream: `uu_app()` (vendor/uutils-coreutils/src/uu/stat/src/stat.rs), with GNU's
    // `--cached` kept for `--help` and refused by `parse()` (card §3).
    clap::Command::new("stat")
        .about("display file or file system status")
        // GNU's usage line (stat.c:1765); clap would otherwise write its own from the
        // argument definitions.
        .override_usage("stat [OPTION]... FILE...")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .infer_long_args(true)
        // GNU takes an option again and the last one wins (`stat -c %n -c %s`, `stat -L -L`);
        // without this clap refuses the second occurrence. Upstream's `uu_app()` sets it too.
        .args_override_self(true)
        .arg(
            Arg::new("dereference")
                .short('L')
                .long("dereference")
                .help("follow links")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new("file-system")
                .short('f')
                .long("file-system")
                .help("display file system status instead of file status")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new("format")
                .short('c')
                .long("format")
                .value_name("FORMAT")
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString))
                .help("use the specified FORMAT instead of the default; output a newline after each use of FORMAT"),
        )
        .arg(
            Arg::new("printf")
                .long("printf")
                .value_name("FORMAT")
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString))
                .help("like --format, but interpret backslash escapes, and do not output a mandatory trailing newline; if you want a newline, include \\n in FORMAT"),
        )
        .arg(
            Arg::new("terse")
                .short('t')
                .long("terse")
                .help("print the information in terse form")
                .action(ArgAction::SetTrue),
        )
        .arg(
            // out of scope (card §3): shown, refused by `parse()`. It still takes its
            // value the way GNU's option does — `stat --cached --help` gives GNU
            // `invalid argument ‘--help’ for ‘--cached’`, not a help print — so the value
            // may be a word that looks like an option.
            Arg::new("cached")
                .long("cached")
                .value_name("MODE")
                .allow_hyphen_values(true)
                .help("specify how to use cached attributes; useful on remote file systems. MODE can be: always, never, or default"),
        )
        .arg(
            Arg::new("help")
                .long("help")
                .help("display this help and exit")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new("version")
                .long("version")
                .help("output version information and exit")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new("operands")
                .value_name("FILE")
                .num_args(0..)
                .value_parser(value_parser!(OsString)),
        )
}

/// The text of `stat --help` (stdout, exit 0). G11 asks for every in-scope option to be
/// listed; the wording of the option rows is GNU's (`--cached` is listed as GNU lists it
/// and refused by `parse()`, card §3). GNU's own page adds the `%`-directive table and the
/// three built-in format blocks; those are in `USAGE.md` and in `gvnix help stat`.
pub fn help_text() -> String {
    command().render_help().to_string()
}

/// The text of `stat --version` (stdout, exit 0). GNU prints its package and copyright;
/// gvnix names itself, as the `uname`, `echo` and `dirname` applets do.
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Stat as gvnix_applet_api::AppletImpl>::META)
}

pub fn parse(m: &clap::ArgMatches, ctx: &ParseCtx) -> Result<StatArgs, UsageError> {
    // `--help`/`--version` end option processing and exit (the core truncates what reaches
    // clap, `xtask`-independent of that: crates/gvnix-applet-api/src/registry.rs:200-207).
    let display = match (m.get_flag("help"), m.get_flag("version")) {
        (true, _) => Some(Display::Help),
        (_, true) => Some(Display::Version),
        _ => None,
    };
    if let Some(d) = display {
        return Ok(StatArgs {
            dereference: false,
            file_system: false,
            terse: false,
            display: Some(d),
            format: None,
            use_printf: false,
            quoting: None,
            locale_typographic: locale_has_typographic_quotes(ctx),
            warnings: Vec::new(),
            tz: Tz::utc(),
            operands: Vec::new(),
        });
    }
    // GNU sets `format`, `interpret_backslash_escapes` and `trailing_delim` together in
    // each option's case (stat.c:1904-1914), so whichever came last wins.
    let use_printf = match (m.index_of("printf"), m.index_of("format")) {
        (Some(p), Some(c)) => p > c,
        (Some(_), None) => true,
        _ => false,
    };
    let format = match (m.index_of("printf"), m.index_of("format")) {
        (Some(p), Some(c)) if p > c => m.get_one::<OsString>("printf"),
        (_, Some(_)) => m.get_one::<OsString>("format"),
        (Some(_), None) => m.get_one::<OsString>("printf"),
        _ => None,
    }
    .map(|s| s.as_encoded_bytes().to_vec());
    if m.contains_id("cached") {
        return Err(UsageError::unsupported("--cached"));
    }
    let operands: Vec<OsString> = m
        .get_many::<OsString>("operands")
        .map(|v| v.cloned().collect())
        .unwrap_or_default();
    if operands.is_empty() {
        // GNU stat.c:1953-1956: `stat: missing operand` + the try-help line, status 1.
        return Err(UsageError::new("missing operand"));
    }

    // `%C` is out of scope (card §3), so a format that asks for it is refused rather than
    // half-implemented. The tokens are parsed here only to find that directive.
    if let Some(f) = &format {
        let (tokens, _) = crate::upstream::format::generate_tokens(f, use_printf, true, false);
        if tokens.iter().any(|t| {
            matches!(
                t,
                crate::upstream::format::Token::Directive { format: b'C', .. }
            )
        }) {
            return Err(UsageError::unsupported("%C"));
        }
    }

    // `getenv_quoting_style` (stat.c:1050-1067): read QUOTING_STYLE only for a format the
    // user gave that mentions %N; the built-in formats print names unquoted.
    let mut warnings = Vec::new();
    let mut quoting = None;
    let locale_typographic = locale_has_typographic_quotes(ctx);
    if let Some(f) = &format
        && f.windows(2).any(|w| w == b"%N")
    {
        // the default for a format that asks for `%N` (stat.c:1066)
        quoting = Some(Quoting::ShellEscapeAlways);
        if let Some(v) = ctx.env.get(OsStr::new("QUOTING_STYLE")) {
            match v.to_str().and_then(Quoting::argmatch) {
                Some(q) => quoting = Some(q),
                None => {
                    // GNU reports the value with `quote ()` (stat.c:1062), whose quotation
                    // marks are the run's locale's (see `locale_has_typographic_quotes`).
                    let q = crate::quote::Options {
                        style: Quoting::Locale,
                        too: Vec::new(),
                        locale_typographic,
                    };
                    let quoted = crate::quote::quote_name(v.as_encoded_bytes(), &q, false).bytes;
                    warnings.push(format!(
                        "ignoring invalid value of environment variable QUOTING_STYLE: {}",
                        String::from_utf8_lossy(&quoted) // lint: allow(lossy) a message
                    ));
                }
            }
        }
    }

    Ok(StatArgs {
        dereference: m.get_flag("dereference"),
        file_system: m.get_flag("file-system"),
        terse: m.get_flag("terse"),
        display: None,
        format,
        use_printf,
        quoting,
        locale_typographic,
        warnings,
        // the run's zone as glibc reads it: `TZ` (a zone file under `TZDIR`, an absolute
        // path or a POSIX string), `TZDIR`, and `/etc/localtime` when `TZ` is unset
        // (`ParseCtx::tz`, api-0.92) — the same zone GNU's `localtime_r` settles on.
        tz: ctx.tz(),
        operands,
    })
}

/// `%N`'s rendering of a name: quoted in the arguments' style, raw for the built-in
/// formats.
pub fn quoted_name(a: &StatArgs, name: &[u8]) -> Quoted {
    match a.quoting {
        None => Quoted {
            bytes: name.to_vec(),
            width: name.len(),
            quoted: false,
        },
        Some(style) => crate::quote::quote_name(
            name,
            &crate::quote::Options {
                style,
                too: Vec::new(),
                locale_typographic: a.locale_typographic,
            },
            false,
        ),
    }
}

/// The quotation marks of the `locale` and `clocale` styles come from the run's locale:
/// gnulib asks its message catalogue for "`" and "'" (`gettext_quote`,
/// lib/quotearg.c:197-231), whose UTF-8 locales answer U+2018/U+2019; with no answer,
/// `locale` falls back to `'` and `clocale` to `"` (lib/quotearg.c:327-363). No Rust
/// catalogue reader here, so the codeset decides — the same rule the core's
/// `Collation::from_ctx` follows for collation, reading the same variables
/// (CONTRACT_REQUEST.md asks the core for a locale query an applet may use).
///
/// Measured with the pinned GNU on the name `'`:
/// `QUOTING_STYLE=locale LC_ALL=C stat -c '%N'` → `'\''`, with `LC_ALL=C.UTF-8` → `‘'’`;
/// `clocale` → `"'"` and `‘'’`.
fn locale_has_typographic_quotes(ctx: &ParseCtx) -> bool {
    // glibc's `setlocale (LC_ALL, "")`: LC_ALL, then the individual category (here
    // LC_CTYPE, the codeset), then LANG; an empty value means the variable is unset.
    let name = ["LC_ALL", "LC_CTYPE", "LANG"]
        .iter()
        .find_map(|k| ctx.env_str(k).filter(|v| !v.is_empty()))
        .unwrap_or_default();
    // `<language>[_<territory>][.<codeset>][@modifier]`: only a multibyte codeset can
    // hold the typographic marks at all. glibc matches a codeset name by its alphanumeric
    // characters in order (`iso88591` = ISO-8859-1, `utf8` = UTF-8), so they are the only
    // characters compared.
    let Some(rest) = name.split('.').nth(1) else {
        return false;
    };
    let codeset: String = rest
        .split('@')
        .next()
        .unwrap_or("")
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .take(16)
        .collect();
    codeset.starts_with("utf8") || codeset.starts_with("utf16") || codeset.starts_with("utf32")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(argv: &[&str]) -> StatArgs {
        let v: Vec<OsString> = argv.iter().map(OsString::from).collect();
        // the argv `command()` sees, program name included
        let m = command().try_get_matches_from(v).expect("clap");
        parse(&m, &ParseCtx::default()).expect("parse")
    }

    fn code(argv: &[&str]) -> (String, u8) {
        let v: Vec<OsString> = argv.iter().map(OsString::from).collect();
        let m = command().try_get_matches_from(v).expect("clap");
        match parse(&m, &ParseCtx::default()) {
            Ok(_) => (String::new(), 0),
            Err(e) => (e.message, e.code.unwrap_or(1)),
        }
    }

    #[test]
    fn defaults_have_no_format_and_no_quoting() {
        let a = args(&["stat", "f"]);
        assert!(!a.dereference && !a.file_system && !a.terse);
        assert_eq!(a.format, None);
        assert!(!a.use_printf);
        assert_eq!(a.quoting, None);
        assert_eq!(a.operands, [OsString::from("f")]);
    }

    /// A `ParseCtx` as the dispatcher builds one: the environment in `env`, and the zone
    /// file in `localtime` — `/etc/localtime` in a real run, `None` means UTC (api-0.92).
    /// `TZDIR` is the pinned tree the goldens and the reference container both read, so the
    /// zone named here is the zone recorded there.
    fn zone_ctx(env: &[(&str, &str)], localtime: Option<&str>) -> ParseCtx {
        let mut c = ParseCtx::default();
        for (k, v) in env {
            c.env.insert(OsString::from(*k), OsString::from(*v));
        }
        c.localtime = localtime.map(std::path::PathBuf::from);
        c
    }

    fn zone_of(argv: &[&str], c: &ParseCtx) -> Tz {
        let v: Vec<OsString> = argv.iter().map(OsString::from).collect();
        let m = command().try_get_matches_from(v).expect("clap");
        parse(&m, c).expect("parse").tz
    }

    /// The zone is the run's, and the offset is the one in effect at each instant — the
    /// `+0000` of the pilot's `Tz::parse` for a zone name was the whole 0.1.1 bug. The
    /// offsets and the two instants (2025-07-15 and 2026-01-15, 12:00 UTC) are what the
    /// pinned GNU answers for the same `TZ` (`cargo xtask gnu-run stat -- -c '%y' f`);
    /// the goldens `stat-tz-*` pin the rendered bytes.
    #[test]
    fn the_run_zone_is_ctx_tz() {
        let tzdir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../vendor/tzdata/2026f");
        let set = |zone: &str| zone_ctx(&[("TZ", zone), ("TZDIR", tzdir)], None);
        let jul = 1_752_580_800; // 2025-07-15 12:00 UTC
        let jan = 1_768_478_400; // 2026-01-15 12:00 UTC

        // Both sides of the zone's own rule, not one answer per run.
        let t = zone_of(&["stat", "-c", "%y", "f"], &set("America/New_York"));
        assert_eq!((t.offset_at(jul), t.is_dst_at(jul)), (-4 * 3600, true));
        assert_eq!((t.offset_at(jan), t.is_dst_at(jan)), (-5 * 3600, false));
        // A half-hour standard offset and a half-hour DST step.
        let t = zone_of(&["stat", "-c", "%y", "f"], &set("Australia/Lord_Howe"));
        assert_eq!(
            (t.offset_at(jul), t.is_dst_at(jul)),
            (10 * 3600 + 1800, false)
        );
        assert_eq!((t.offset_at(jan), t.is_dst_at(jan)), (11 * 3600, true));
        // Europe/Dublin's standard time is +0100 and its winter is the negative side.
        let t = zone_of(&["stat", "-c", "%y", "f"], &set("Europe/Dublin"));
        assert_eq!(t.offset_at(jul), 3600);
        assert_eq!(t.offset_at(jan), 0);
        // A POSIX rule string names a zone with no files at all.
        let t = zone_of(&["stat", "-c", "%y", "f"], &set("EST5EDT,M3.2.0,M11.1.0"));
        assert_eq!(t.offset_at(jul), -4 * 3600);
        assert_eq!(t.offset_at(jan), -5 * 3600);
        // A name with no zone file is glibc's fallback, not an error. Measured against the
        // reference with the same `TZDIR`.
        let t = zone_of(&["stat", "-c", "%y", "f"], &set("Asia/Nowhere"));
        assert_eq!(t.offset_at(jan), 0);
        // And with no `TZ` at all, the run's own zone file — which is `/etc/localtime`.
        let c = zone_ctx(&[("TZDIR", tzdir)], Some(&format!("{tzdir}/Asia/Kolkata")));
        let t = zone_of(&["stat", "-c", "%y", "f"], &c);
        assert_eq!(t.offset_at(jan), 5 * 3600 + 1800);
    }

    #[test]
    fn every_in_scope_flag_alone() {
        assert!(args(&["stat", "-L", "f"]).dereference);
        assert!(args(&["stat", "-f", "f"]).file_system);
        assert!(args(&["stat", "-t", "f"]).terse);
        assert_eq!(
            args(&["stat", "-c", "%n", "f"]).format,
            Some(b"%n".to_vec())
        );
        let a = args(&["stat", "--printf=%n\\n", "f"]);
        assert_eq!(a.format, Some(b"%n\\n".to_vec()));
        assert!(a.use_printf);
        assert_eq!(
            args(&["stat", "--format", "%s", "f"]).format,
            Some(b"%s".to_vec())
        );
    }

    /// A format that starts with `-` is the option's value, not a flag (`test_format_
    /// hyphen_leading_as_separate_arg`, and GNU: `stat -c '-%n' /` prints `-/`).
    #[test]
    fn a_hyphen_leading_format_is_a_value() {
        for opt in ["-c", "--format", "--printf"] {
            let a = args(&["stat", opt, "-%n", "/"]);
            assert_eq!(a.format, Some(b"-%n".to_vec()), "{opt}");
        }
    }

    #[test]
    fn combined_short_flags_and_long_forms() {
        let a = args(&["stat", "-Lt", "f"]);
        assert!(a.dereference && a.terse);
        // an abbreviated long option (clap infer_long_args), as GNU's getopt allows
        assert_eq!(
            args(&["stat", "--for=%n", "f"]).format,
            Some(b"%n".to_vec())
        );
        assert!(args(&["stat", "--fil", "f"]).file_system);
        // `-c` with a separate value, then the end of options
        let a = args(&["stat", "-c", "%n", "--", "-f"]);
        assert_eq!(a.operands, [OsString::from("-f")]);
    }

    #[test]
    fn the_last_format_wins() {
        let a = args(&["stat", "-c", "%n", "--printf=%s", "f"]);
        assert_eq!(a.format, Some(b"%s".to_vec()));
        assert!(a.use_printf);
    }

    #[test]
    fn no_operand_is_gnus_missing_operand() {
        let (msg, _) = code(&["stat"]);
        assert_eq!(msg, "missing operand");
    }

    #[test]
    fn out_of_scope_is_refused() {
        // card §3: --cached and %C are listed in --help and refused
        let (msg, _) = code(&["stat", "--cached", "never", "f"]);
        assert_eq!(msg, "option '--cached' is not supported by gvnix yet");
        let (msg, _) = code(&["stat", "-c", "%C", "f"]);
        assert_eq!(msg, "option '%C' is not supported by gvnix yet");
        // `%%C` is a literal `%` and a `C`: it is not the directive
        assert!(args(&["stat", "-c", "%%C", "f"]).format.is_some());
    }

    /// An option takes the next word as its value even when it looks like an option
    /// (glibc's rule, and GNU's output shows it): `stat -c --help f` prints the format
    /// `--help`, and `stat --cached --help` reports `--cached` (measured: GNU answers
    /// `invalid argument ‘--help’ for ‘--cached’`, so neither one prints the help).
    #[test]
    fn an_option_value_that_looks_like_an_option_is_still_a_value() {
        let a = args(&["stat", "-c", "--help", "f"]);
        assert_eq!(a.format.as_deref(), Some(b"--help".as_slice()));
        assert_eq!(a.display, None);
        let (msg, _) = code(&["stat", "--cached", "--help"]);
        assert_eq!(msg, "option '--cached' is not supported by gvnix yet");
        let (msg, _) = code(&["stat", "--cached", "--version"]);
        assert_eq!(msg, "option '--cached' is not supported by gvnix yet");
    }

    /// GNU parses its options in order and each one sets the three variables together
    /// (stat.c:1904-1914), so the last of `-c`/`--format`/`--printf` wins, and giving the
    /// same option twice is not an error. Measured:
    ///   stat -c %n -c %s f → `12`        stat -L -L -c %F l → the target's type
    ///   stat --printf %s -c %n f → `f`   stat -c %n --printf %s f → `12` without a newline
    #[test]
    fn a_repeated_option_is_taken_again_and_the_last_one_wins() {
        let a = args(&["stat", "-c", "%n", "-c", "%s", "f"]);
        assert_eq!(a.format.as_deref(), Some(b"%s".as_slice()));
        assert!(!a.use_printf);
        let a = args(&["stat", "--printf", "%s", "-c", "%n", "f"]);
        assert_eq!(a.format.as_deref(), Some(b"%n".as_slice()));
        assert!(!a.use_printf);
        let a = args(&["stat", "-c", "%n", "--printf", "%s", "f"]);
        assert_eq!(a.format.as_deref(), Some(b"%s".as_slice()));
        assert!(a.use_printf);
        let a = args(&["stat", "-L", "-L", "-f", "-f", "-t", "-t", "f"]);
        assert!(a.dereference && a.file_system && a.terse);
    }

    #[test]
    fn quoting_style_only_for_a_format_that_uses_percent_n() {
        let parse_with = |env: Option<&str>, fmt: &str| {
            let mut c = ParseCtx::default();
            if let Some(v) = env {
                c.env.insert("QUOTING_STYLE".into(), v.into());
            }
            let m = command()
                .try_get_matches_from([
                    OsString::from("stat"),
                    OsString::from("-c"),
                    OsString::from(fmt),
                    OsString::from("f"),
                ])
                .expect("clap");
            parse(&m, &c).expect("parse")
        };
        // without %N the style is never set and the environment is never read
        assert_eq!(parse_with(None, "%s").quoting, None);
        assert_eq!(parse_with(Some("c"), "%s").quoting, None);
        // the default for a format that uses %N (stat.c:1066)
        assert_eq!(
            parse_with(None, "%N").quoting,
            Some(Quoting::ShellEscapeAlways)
        );
        assert_eq!(parse_with(Some("c"), "%N").quoting, Some(Quoting::C));
        assert_eq!(
            parse_with(Some("shell-escape-always"), "%N").quoting,
            Some(Quoting::ShellEscapeAlways)
        );
        // an unambiguous abbreviation matches, as gnulib's ARGMATCH does; an ambiguous
        // one is the invalid case (measured: QUOTING_STYLE=shell-es warns)
        assert_eq!(
            parse_with(Some("shell-al"), "%N").quoting,
            Some(Quoting::ShellAlways)
        );
        let a = parse_with(Some("fromage"), "%N");
        assert_eq!(a.quoting, Some(Quoting::ShellEscapeAlways));
        assert_eq!(a.warnings.len(), 1);
        assert!(a.warnings[0].starts_with("ignoring invalid value of environment"));
        // GNU quotes the value with `quote ()`, whose marks come from the run's locale:
        // no locale in this context, so the C locale's ASCII pair
        // (`QUOTING_STYLE=fromage LC_ALL=C stat -c '%N' f`), and the typographic pair in
        // a UTF-8 locale (`LC_ALL=C.UTF-8` gives ‘fromage’).
        assert!(a.warnings[0].contains("'fromage'"), "{}", a.warnings[0]);
        let mut c = ParseCtx::default();
        c.env.insert("QUOTING_STYLE".into(), "fromage".into());
        c.env.insert("LC_ALL".into(), "C.UTF-8".into());
        let m = command()
            .try_get_matches_from([
                OsString::from("stat"),
                OsString::from("-c"),
                OsString::from("%N"),
                OsString::from("f"),
            ])
            .expect("clap");
        let a = parse(&m, &c).expect("parse");
        assert!(
            a.warnings[0].contains("\u{2018}fromage\u{2019}"),
            "{}",
            a.warnings[0]
        );
        // the built-in formats quote nothing (DEFAULT_QUOTING_STYLE, quotearg.h:268)
        assert_eq!(parse_with(Some("c"), "").quoting, None);
        // `%%N` contains the two bytes, so GNU parses the style (and warns) without
        // ever quoting: measured `QUOTING_STYLE=zzz stat -c '%%N' f`
        let a = parse_with(Some("zzz"), "%%N");
        assert_eq!(a.warnings.len(), 1);
    }

    /// Which run gives the `locale`/`clocale` styles the typographic marks: glibc's
    /// `setlocale (LC_ALL, "")` decides which locale is in force, and only a multibyte
    /// codeset can hold them. Measured with GNU 9.4 on a file named `'`:
    ///   LC_ALL=C        → '\'          LC_ALL=C.UTF-8   → ‘'’
    ///   LC_ALL=POSIX    → '\'          LC_ALL=en_US.UTF-8 → ‘'’
    #[test]
    fn which_locale_has_the_typographic_quotes() {
        let for_env = |vars: &[(&str, &str)]| {
            let mut c = ParseCtx::default();
            for (k, v) in vars {
                c.env.insert(k.into(), v.into());
            }
            locale_has_typographic_quotes(&c)
        };
        assert!(!for_env(&[]), "no locale variable is the C locale");
        assert!(!for_env(&[("LC_ALL", "C")]));
        assert!(!for_env(&[("LC_ALL", "POSIX")]));
        assert!(
            !for_env(&[("LC_ALL", "not-a-locale")]),
            "setlocale fails → C"
        );
        assert!(!for_env(&[("LANG", "en_US.iso88591")],), "single-byte");
        assert!(for_env(&[("LC_ALL", "C.UTF-8")]));
        assert!(
            for_env(&[("LC_ALL", "c.utf8")]),
            "the codeset is matched loosely"
        );
        assert!(for_env(&[("LANG", "en_US.UTF-8")]), "LANG is the fallback");
        assert!(
            for_env(&[("LANG", "en_US.UTF-8@euro")]),
            "a modifier is not the codeset"
        );
        // LC_ALL wins over the others; an empty value means the variable is unset
        assert!(!for_env(&[("LC_ALL", "C"), ("LANG", "C.UTF-8")]));
        assert!(for_env(&[("LC_ALL", ""), ("LANG", "C.UTF-8")],));
        assert!(for_env(&[("LC_CTYPE", "C.UTF-8"), ("LANG", "C")],));
    }

    #[test]
    fn the_operand_list_keeps_odd_names() {
        let a = args(&["stat", "a b", "-", ""]);
        assert_eq!(
            a.operands,
            [OsString::from("a b"), OsString::from("-"), OsString::new()]
        );
    }
}
