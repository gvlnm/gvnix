use std::ffi::OsString;

use clap::{Arg, ArgAction, Command};
use gvnix_applet_api::getopt::{LongMatch, OptTable, ValueKind};
use gvnix_applet_api::prelude::*;

// In-scope options (spec card §2), in GNU's `long_options` order (`tac.c:96-106`), so an
// ambiguous abbreviation would list the candidates in the reference's order — none of
// tac's five long option names is a prefix of another, so `--sep`, `--reg`, `--bef` all
// resolve (measured: `--bef`, `--reg -s x`, `--sep=,`, `--s=,`).
//
//   -b, --before                 attach separators before records, not trailing
//   -r, --regex                  interpret SEPARATOR as a regular expression — declared and
//                                listed in `--help`, and refused by `parse` (step 2, NOTES.md)
//   -s, --separator=SEPARATOR    use SEPARATOR, if not newline
//   --help / --version
//   FILE… / -                    operands; `-` is stdin and may repeat.
//
// No value is checked by clap: the option loop is replayed over `c.args` by `scan` below,
// because GNU's messages and exit status are not clap's (`tac -x` says `invalid option
// -- 'x'` and exits 1, and `tac -r -s ''` says `separator cannot be empty` with no
// `Try 'tac --help'` line). The `-s` value is taken with `value_os`-equivalent bytes in
// the replay, and `-b -r -s x` in any order means the same thing (§2).
mod options {
    pub const BEFORE: &str = "before";
    pub const REGEX: &str = "regex";
    pub const SEPARATOR: &str = "separator";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
    pub const FILE: &str = "file";
}

/// The option table in GNU's spelling, with `-r` declared (so `--help` lists it) and
/// refused by [`parse`].
pub fn command() -> Command {
    // GNU's optstring is `"b+s:r:"`: `-` is the only operand spelling that means stdin,
    // and everything that is not an option is an operand, in order (§2).
    Command::new("tac")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .override_usage("tac [OPTION]... [FILE]...")
        // glibc's `getopt_long` resolves an abbreviation of a long name that is
        // unambiguous, and tac's five names are pairwise unambiguous as prefixes (04 §8);
        // measured against the reference: `--bef`, `--reg`, `--sep=,`, `--s=,`.
        .infer_long_args(true)
        // GNU prints the usage line first and lists no positional operands; clap
        // puts the description first and adds an Arguments block.
        .help_template("{usage-heading} {usage}\n\n{about-with-newline}\n{options}\n{after-help}")
        .about("Write each FILE... to standard output, last record first.")
        .arg(
            Arg::new(options::BEFORE)
                .short('b')
                .long(options::BEFORE)
                // `Count`, not `SetTrue`: glibc's loop takes `-b` as often as it is given
                // (`b+s:`'s `+`), and clap's `SetTrue` would answer a repeat with its own
                // "cannot be used multiple times". `scan` is what decides (optstring `+`).
                .action(ArgAction::Count)
                .help("attach separators before each record instead of trailing"),
        )
        .arg(
            Arg::new(options::REGEX)
                .short('r')
                .long(options::REGEX)
                .action(ArgAction::Count) // as `-b`: a repeat is not an error (optstring `r:`)
                // Declared so that `--help` lists it (08 §2) and getopt's own messages stay
                // the reference's; `parse` is what refuses it.
                .help("interpret SEPARATOR as a regular expression"),
        )
        .arg(
            Arg::new(options::SEPARATOR)
                .short('s')
                .long(options::SEPARATOR)
                .action(ArgAction::Set)
                .num_args(1)
                // `tac -s - file` takes `-` as the separator, as glibc's getopt does;
                // `tac -s 'a b'` takes a value with a space in it.
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString))
                // The default is GNU's `separator = "\n"` (`tac.c:143`); the replay below
                // is what actually decides, this only keeps clap from failing.
                .default_value("\n")
                .value_name("SEPARATOR")
                .help("use SEPARATOR instead of newline to match records"),
        )
        // `SetTrue`, not `Count`: the core's getopt walk only ends option processing at
        // `--help`/`--version` declared this way (or with clap's own Help/Version action),
        // so `tac --help --definitely-invalid` must not reach the later argument (glibc's
        // order; golden `tac-err-help-ends-options`). A repeat is not an error for clap's
        // `SetTrue` either, and `scan` is what prints the help once (`tac --help --help`).
        .arg(
            Arg::new(options::HELP)
                .long(options::HELP)
                .action(ArgAction::SetTrue)
                .help("display this help and exit"),
        )
        .arg(
            Arg::new(options::VERSION)
                .long(options::VERSION)
                .action(ArgAction::SetTrue)
                .help("output version information and exit"),
        )
        .arg(
            Arg::new(options::FILE)
                .action(ArgAction::Append)
                .num_args(0..)
                .value_parser(value_parser!(OsString)),
        )
        .after_help(
            "With no FILE, or when FILE is -, read standard input.\n\n\
             By default tac matches newline, and puts the separator at the end of each\n\
             record as it was in the input. With -b the separator is attached to the\n\
             record that follows it. With -r SEPARATOR is a regular expression matched\n\
             leftmost-longest; an empty SEPARATOR is an error there, while without -r it\n\
             means the NUL byte.\n\n\
             GNU's option parser has no -h or -V; they are not accepted here either.\n",
        )
}

/// The default separator, what `tac.c:143` initialises `separator` to.
pub const DEFAULT_SEPARATOR: &[u8] = b"\n";

/// What `--help`/`--version` selected, kept as a variant so `parse` and `run` agree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// The parsed options (§2). `separator` is the operand text as bytes; `None` means the
/// default newline, which is what `tac.c` initialises `separator` to.
#[derive(Clone, Debug, Default)]
pub struct TacArgs {
    /// `-b`: attach the separator to the record that follows it.
    pub before: bool,
    /// `-r`: the separator is a regular expression.
    pub regex: bool,
    /// `-s`: the separator as given; `Some(b"")` is NUL without `-r`, an error with it.
    pub separator: Option<OsString>,
    /// Operands, in the order given. Empty means the stage input.
    pub operands: Vec<OsString>,
    pub display: Option<Display>,
}

impl TacArgs {
    /// The separator to search for, byte for byte (`tac.c:130-135`): `-s STRING`, the
    /// newline when `-s` was not given, and the NUL byte when `-s` was given empty.
    /// Measured in the reference image: `printf 'a\0b\0' | tac -s ''` prints `b\0a\0`, and
    /// `printf 'a\nb\n' | tac -s ''` prints `a\nb\n` unchanged (no NUL to split on).
    pub fn separator(&self) -> Vec<u8> {
        let Some(s) = &self.separator else {
            return DEFAULT_SEPARATOR.to_vec();
        };
        let b = s.as_encoded_bytes();
        if b.is_empty() {
            b"\0".to_vec()
        } else {
            b.to_vec()
        }
    }
}

/// How the option loop stopped.
#[derive(Debug)]
enum Stop {
    /// A glibc option error: printed with the `Try 'tac --help'` line, exit 1.
    Usage(String),
}

/// The result of the replay: what `tac.c`'s `main` keeps while it walks `optarg`.
#[derive(Debug, Default)]
struct Scan {
    before: bool,
    regex: bool,
    separator: Option<OsString>,
    operands: Vec<OsString>,
    display: Option<Display>,
    stopped: Option<Stop>,
}

/// glibc `getopt_long` over the option list (`tac.c:108` optstring `"b+s:r:"`).
///
/// The core has already run the same model over the arguments before `parse` is called
/// (04 §2); this replay turns the options into values and answers with GNU's exact text.
fn scan(args: &[OsString], table: &OptTable) -> Scan {
    let mut s = Scan::default();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        i += 1;
        let b = a.as_encoded_bytes();
        // glibc's wording quotes the argument as typed; option names are ASCII, and a
        // non-UTF-8 argument is only ever an operand or a separator value.
        let tok = String::from_utf8_lossy(b).into_owned(); // lint: allow(lossy) glibc messages
        if b == b"--" {
            s.operands.extend_from_slice(&args[i..]);
            return s;
        }
        if let Some(long) = b.strip_prefix(b"--") {
            let (name, inline): (&[u8], Option<&[u8]>) = match long.iter().position(|c| *c == b'=')
            {
                Some(p) => (&long[..p], Some(&long[p + 1..])),
                None => (long, None),
            };
            let key = String::from_utf8_lossy(name); // lint: allow(lossy) names are ASCII
            let (full, kind) = match table.lookup_long(&key) {
                LongMatch::Found(full, kind) => (full, kind),
                LongMatch::Ambiguous(c) => {
                    let list: Vec<String> = c.iter().map(|n| format!("'--{n}'")).collect();
                    s.stopped = Some(Stop::Usage(format!(
                        "option '{tok}' is ambiguous; possibilities: {}",
                        list.join(" ")
                    )));
                    return s;
                }
                LongMatch::None => {
                    s.stopped = Some(Stop::Usage(format!("unrecognized option '{tok}'")));
                    return s;
                }
            };
            match (kind, inline) {
                (ValueKind::None, Some(_)) => {
                    s.stopped = Some(Stop::Usage(format!(
                        "option '--{full}' doesn't allow an argument"
                    )));
                    return s;
                }
                (ValueKind::None, None) => {
                    if !apply_flag(&mut s, &full) {
                        return s; // `--help`/`--version`: glibc prints and exits here
                    }
                }
                (ValueKind::Required | ValueKind::Optional, Some(v)) => {
                    apply_value(&mut s, &full, v);
                }
                (ValueKind::Required | ValueKind::Optional, None) => {
                    if i >= args.len() {
                        s.stopped = Some(Stop::Usage(format!(
                            "option '--{full}' requires an argument"
                        )));
                        return s;
                    }
                    let v = args[i].as_encoded_bytes();
                    i += 1;
                    apply_value(&mut s, &full, v);
                }
            }
            continue;
        }
        let Some(cluster) = b.strip_prefix(b"-").filter(|c| !c.is_empty()) else {
            s.operands.push(a.clone()); // an operand; GNU's getopt permutes
            continue;
        };
        let mut k = 0;
        while k < cluster.len() {
            let c = cluster[k] as char;
            match table.short(c) {
                None => {
                    s.stopped = Some(Stop::Usage(format!("invalid option -- '{c}'")));
                    return s;
                }
                Some(ValueKind::None) => {
                    if !apply_flag_short(&mut s, c) {
                        return s;
                    }
                    k += 1;
                }
                Some(ValueKind::Required | ValueKind::Optional) => {
                    let value: &[u8] = if k + 1 < cluster.len() {
                        // `-s,` and `-s=,`: the value is exactly the rest of the cluster.
                        &cluster[k + 1..]
                    } else if i < args.len() {
                        let v = args[i].as_encoded_bytes();
                        i += 1;
                        v
                    } else {
                        s.stopped =
                            Some(Stop::Usage(format!("option requires an argument -- '{c}'")));
                        return s;
                    };
                    apply_value(&mut s, &c.to_string(), value);
                    break;
                }
            }
        }
    }
    s
}

/// Applies a no-value option reached by its long name; false ends the loop.
fn apply_flag(s: &mut Scan, long: &str) -> bool {
    match long {
        options::BEFORE => s.before = true,
        options::REGEX => s.regex = true,
        options::HELP => {
            s.display = Some(Display::Help);
            return false;
        }
        options::VERSION => {
            s.display = Some(Display::Version);
            return false;
        }
        _ => {}
    }
    true
}

/// The same for a short option.
fn apply_flag_short(s: &mut Scan, c: char) -> bool {
    match c {
        'b' => s.before = true,
        'r' => s.regex = true,
        // GNU's optstring has no `h` or `V`; the caller rejects them before this point.
        _ => {}
    }
    true
}

/// `-s`/`--separator`: the value, byte for byte, exactly as it arrived (`OsStr` bytes, so a
/// separator need not be UTF-8). Empty is meaningful — `separator()` turns it into the NUL
/// byte, as `tac.c:132-135` does — and is only refused together with `-r`, which step 2
/// checks after the loop, as `tac.c:165-167` does.
fn apply_value(s: &mut Scan, _which: &str, value: &[u8]) {
    s.separator = Some(crate::platform::os_from_bytes(value));
}

/// `tac.c:151-163` prints the help and version itself; `-h`/`-V` are not options.
pub fn help_text() -> String {
    let mut t = command().render_help().to_string();
    if !t.ends_with('\n') {
        t.push('\n');
    }
    t
}

pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Tac as gvnix_applet_api::AppletImpl>::META)
}

pub fn parse(m: &ArgMatches, c: &ParseCtx) -> Result<TacArgs, UsageError> {
    // The values come from the replay below, not from clap (see the note above).
    let _ = m;
    let table = OptTable::new(&command());
    let s = scan(&c.args, &table);
    if let Some(Stop::Usage(msg)) = s.stopped {
        return Err(UsageError::new(msg));
    }
    if let Some(d) = s.display {
        // glibc prints from inside the option loop, so nothing after it is looked at:
        // `tac -r -s '' --help` prints the help and exits 0.
        return Ok(TacArgs {
            display: Some(d),
            ..Default::default()
        });
    }
    // Step 1 implements the literal separator only: `-r` is declared (so `--help` lists it,
    // 08 §2) and refused here, after the option loop and after `--help`/`--version`, which
    // glibc answers from inside the loop. Step 2 replaces this with the regex search.
    if s.regex {
        return Err(UsageError::unsupported("-r"));
    }
    // `tac.c:165-167`: after the loop, before anything is compiled, opened or read.
    // `error (EXIT_FAILURE, 0, …)`: one message, no `Try` line, exit 2. Unreachable while
    // `-r` is refused above; kept in GNU's order for step 2.
    #[allow(unreachable_code)]
    if s.regex && s.separator.as_deref().is_some_and(|v| v.is_empty()) {
        return Err(UsageError::fatal("separator cannot be empty", 2));
    }
    Ok(TacArgs {
        before: s.before,
        regex: s.regex,
        separator: s.separator,
        operands: s.operands,
        display: None,
    })
}

/// What the core does: clap first, then `parse` with the raw arguments in `ParseCtx`
/// (04 §8). `ParseCtx::default()` would carry no arguments at all, and `parse` replays
/// them, so a test that only hands clap an `ArgMatches` would see no operands.
#[cfg(test)]
pub(crate) fn matches_for(argv: &[&str]) -> ArgMatches {
    command()
        .try_get_matches_from(
            std::iter::once("tac".to_string()).chain(argv.iter().map(|a| a.to_string())),
        )
        .unwrap_or_else(|e| panic!("clap must accept {argv:?}: {e}"))
}

#[cfg(test)]
pub(crate) fn ctx_for(argv: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "tac".into(),
        args: argv.iter().map(OsString::from).collect(),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    /// The replay `parse` runs, without its checks (so `-r` reaches `Scan::regex` here,
    /// which is what the abbreviation tests look at).
    fn args(argv: &[&str]) -> TacArgs {
        let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
        let table = OptTable::new(&command());
        let s = scan(&raw, &table);
        assert!(s.stopped.is_none(), "{s:?}");
        TacArgs {
            before: s.before,
            regex: s.regex,
            separator: s.separator,
            operands: s.operands,
            display: s.display,
        }
    }

    /// What `parse` answers for these arguments: the value, or the usage error.
    fn parsed(argv: &[&str]) -> Result<TacArgs, UsageError> {
        parse(&matches_for(argv), &ctx_for(argv))
    }

    fn refused(argv: &[&str]) -> UsageError {
        match parsed(argv) {
            Err(e) => e,
            Ok(a) => panic!("{argv:?}: expected a usage error, got {a:?}"),
        }
    }

    #[test]
    fn defaults_are_gnu_s() {
        let a = args(&[]);
        assert!(!a.before && !a.regex);
        assert_eq!(a.separator, None);
        assert!(a.operands.is_empty());
    }

    #[test]
    fn flags_are_position_independent() {
        // §2: `tac -b -s x f` means the same thing in any order (getopt_long permutes).
        let one = args(&["-b", "-s", "x", "f"]);
        let other = args(&["f", "-s", "x", "-b"]);
        assert_eq!(one.before, other.before);
        assert_eq!(one.separator, other.separator);
        assert_eq!(one.operands, other.operands);
    }

    #[test]
    fn separator_of_the_default_and_of_every_spelling_is_the_bytes_to_search() {
        assert_eq!(args(&[]).separator(), b"\n");
        assert_eq!(args(&["-s", ","]).separator(), b",");
        assert_eq!(args(&["-s", "ab"]).separator(), b"ab");
        assert_eq!(args(&["--separator=,"]).separator(), b",");
        // `-s ''` is the NUL byte, as `tac.c:132-135` and the reference both do (§7).
        assert_eq!(args(&["-s", ""]).separator(), b"\0");
    }

    #[test]
    fn separator_values_are_bytes() {
        assert_eq!(
            args(&["-s", ","]).separator.as_deref(),
            Some(OsStr::new(","))
        );
        // The three-spelling set from §8.
        assert_eq!(args(&["-s", ""]).separator.as_deref(), Some(OsStr::new("")));
        assert_eq!(
            args(&["--separator=", ""]).separator.as_deref(),
            Some(OsStr::new(""))
        );
        assert_eq!(
            args(&["--separator", ""]).separator.as_deref(),
            Some(OsStr::new(""))
        );
        // `-s,` and `-s=,` take the rest of the cluster exactly as glibc does.
        assert_eq!(args(&["-s,"]).separator.as_deref(), Some(OsStr::new(",")));
        assert_eq!(args(&["-s=,"]).separator.as_deref(), Some(OsStr::new("=,")));
        // A separator that looks like an option is still a separator.
        assert_eq!(
            args(&["-s", "-b", "f"]).separator.as_deref(),
            Some(OsStr::new("-b"))
        );
        assert_eq!(
            args(&["-s", "--"]).separator.as_deref(),
            Some(OsStr::new("--"))
        );
    }

    #[test]
    fn long_option_abbreviations() {
        // Measured against GNU: `--bef`, `--reg`, `--sep=,`, `--s=,` all resolve.
        let a = args(&["--before", "--regex", "--separator=,"]);
        assert!(a.before && a.regex);
        assert_eq!(a.separator.as_deref(), Some(OsStr::new(",")));
        let a = args(&["--s=,"]);
        assert_eq!(a.separator.as_deref(), Some(OsStr::new(",")));
        let a = args(&["--sep", "xy"]);
        assert_eq!(a.separator.as_deref(), Some(OsStr::new("xy")));
    }

    #[test]
    fn operands_and_stdin_and_double_dash() {
        assert_eq!(args(&["-"]).operands, vec![OsString::from("-")]);
        assert_eq!(args(&["-", "-"]).operands, vec!["-", "-"]);
        assert_eq!(args(&["--", "-b"]).operands, vec!["-b"]);
        assert_eq!(args(&["a", "--", "b"]).operands, vec!["a", "b"]);
        // GNU's getopt permutes: an option after an operand is still an option.
        let a = args(&["f", "-b"]);
        assert!(a.before);
        assert_eq!(a.operands, vec!["f"]);
    }

    #[test]
    fn help_and_version_end_the_loop() {
        assert_eq!(args(&["--help"]).display, Some(Display::Help));
        assert_eq!(args(&["--version"]).display, Some(Display::Version));
        // glibc stops at the first of them: nothing after is looked at.
        let a = args(&["--help", "--bogus"]);
        assert_eq!(a.display, Some(Display::Help));
    }

    #[test]
    fn usage_errors_are_gnu_s() {
        let table = OptTable::new(&command());
        let fault = |argv: &[&str]| {
            let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
            let s = scan(&raw, &table);
            match s.stopped {
                Some(Stop::Usage(m)) => m,
                other => panic!("{argv:?}: {other:?}"),
            }
        };
        // Measured against GNU 9.4 in the reference container.
        assert_eq!(fault(&["-x"]), "invalid option -- 'x'");
        assert_eq!(fault(&["-h"]), "invalid option -- 'h'");
        assert_eq!(fault(&["-V"]), "invalid option -- 'V'");
        assert_eq!(fault(&["--bogus"]), "unrecognized option '--bogus'");
        assert_eq!(fault(&["-s"]), "option requires an argument -- 's'");
        assert_eq!(
            fault(&["--separator"]),
            "option '--separator' requires an argument"
        );
        assert_eq!(
            fault(&["--help=1"]),
            "option '--help' doesn't allow an argument"
        );
    }

    #[test]
    fn regex_is_refused_alone_and_with_a_separator() {
        // Step 1 is the literal separator; `-r` is declared and refused (NOTES.md, step 2).
        for argv in [
            &["-r"][..],
            &["--regex"],
            &["-r", "-s", ","],
            &["-s", "", "-r"],
            // the empty separator is only fatal with `-r`; `-r` is refused first
            &["-b", "-r", "-s", ""],
        ] {
            let e = refused(argv);
            assert_eq!(
                e.message, "option '-r' is not supported by gvnix yet",
                "{argv:?}"
            );
        }
        // An abbreviation resolves the way glibc's `getopt_long` resolves it; clap is
        // given the whole name only, so this goes through `scan` rather than `parse`.
        assert!(args(&["--re"]).regex);
        // Without `-r` an empty separator is the NUL byte, and legal.
        assert_eq!(args(&["-s", ""]).separator, Some(OsString::new()));
        // And the option itself parses; `parse` is what refuses it.
        assert!(args(&["-r"]).regex);
    }

    #[test]
    fn help_and_version_come_before_the_refusal() {
        // glibc answers `--help` from inside the option loop, so `tac -r --help` prints the
        // help and exits 0; the refusal never runs.
        let a = parsed(&["-r", "--help"]).expect("help wins");
        assert_eq!(a.display, Some(Display::Help));
        assert!(!a.regex, "nothing after `--help` is looked at");
    }

    #[test]
    fn help_lists_every_option() {
        // G11: the help text lists every in-scope option.
        let h = help_text();
        for needle in [
            "-b",
            "--before",
            "-r",
            "--regex",
            "-s",
            "--separator",
            "--help",
            "--version",
        ] {
            assert!(h.contains(needle), "{needle} missing from:\n{h}");
        }
        assert!(h.contains("Usage: tac [OPTION]... [FILE]..."), "{h}");
        let v = version_text();
        assert!(
            v.starts_with("tac (gvnix, GNU coreutils compatible) 9.4\n"),
            "{v}"
        );
    }
}
