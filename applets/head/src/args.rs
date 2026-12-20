use crate::upstream::{Mode, Obsolete, parse_obsolete};
use gvnix_applet_api::getopt::{LongMatch, OptTable, ValueKind};
use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2). `command()` starts from upstream `uu_app()` (08 §1.1),
// with the long options in GNU's `long_options` order so an ambiguous abbreviation lists
// the candidates in the reference's order:
//   -c, --bytes=[-]NUM, -n, --lines=[-]NUM, ---presume-input-pipe (undocumented),
//   -q, --quiet, --silent, -v, --verbose, -z, --zero-terminated, --help, --version,
//   FILE… / - — operands; `-` is stdin and may repeat.
// GNU's optstring is `"c:n:qvz0123456789"`: the digits are options, which is how
// `head f -1` reaches `invalid trailing option -- 1`, and the obsolete `-NUM…` form is
// read by `head.c` itself, before getopt, for the first argument only.
//
// No value is checked by clap: the options are replayed over `ctx.args` by `scan` below,
// because GNU's messages and exit status are not clap's (`head -c x` prints one message,
// exit 1, and no `Try 'head --help'` line, while `head -5n` does print one).

/// The ids are upstream's (`src/uu/head/src/cli.rs`), except `HELP`/`VERSION`, which the
/// core recognises as glibc's option-loop exit points (04 §2).
mod options {
    pub const BYTES: &str = "bytes";
    pub const LINES: &str = "lines";
    pub const QUIET: &str = "quiet";
    /// `-q`'s other long name (`head.c`'s `long_options` has both).
    pub const SILENT: &str = "silent";
    pub const VERBOSE: &str = "verbose";
    pub const ZERO: &str = "zero-terminated";
    pub const PRESUME_INPUT_PIPE: &str = "presume-input-pipe";
    /// GNU's own spelling of the same hidden test hook, with a leading dash: the token is
    /// `---presume-input-pipe`. clap will not take a long name starting with `-` (it
    /// declares the alias upstream does), so `scan` answers for the bare form.
    pub const PRESUME_GNU: &str = "-presume-input-pipe";
    pub const FILE: &str = "file";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

/// `--help`/`--version`: glibc prints from inside the option loop and exits, so it wins
/// over anything after it and loses only to an error before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

#[derive(Clone, Debug)]
pub struct HeadArgs {
    pub mode: Mode,
    pub quiet: bool,
    pub verbose: bool,
    pub zero: bool,
    /// `---presume-input-pipe`: GNU's test hook for the non-seekable path. gvnix always
    /// streams (there is no seek in the contract), so it is accepted and has no effect.
    pub presume_input_pipe: bool,
    pub operands: Vec<OsString>,
    pub display: Option<Display>,
    /// A count GNU rejects (`-c x`, `-c -9223372036854775808`): one message, exit 1, no
    /// `Try 'head --help'` line — so it is not a `UsageError`; `run` prints it as an error
    /// record. `None` is the normal case.
    pub error: Option<String>,
}

/// A count given to `-c` or `-n`, with the option that carried it: GNU's message names the
/// option, and only `-c` has the `off_t` limit check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Which {
    Bytes,
    Lines,
}

fn flag(id: &'static str, short: char, long: &'static str, help: &'static str) -> Arg {
    Arg::new(id)
        .short(short)
        .long(long)
        .action(ArgAction::SetTrue)
        .help(help)
}

fn count(id: &'static str, short: char, long: &'static str, help: &'static str) -> Arg {
    Arg::new(id)
        .short(short)
        .long(long)
        .value_name("[-]NUM")
        .action(ArgAction::Set)
        // A value is required, as in GNU's optstring `c:n:`: that is what makes the core's
        // getopt model answer `option requires an argument -- 'c'` and take `-c "- 3"` as
        // one argument. A *missing* value never reaches clap: the model rejects it first.
        .num_args(1)
        .allow_hyphen_values(true)
        .value_parser(value_parser!(OsString))
        .help(help)
}

// upstream: src/uu/head/src/cli.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uu_app`),
// adapted: GNU's `long_options` order and optstring (including the undocumented
// `---presume-input-pipe` and the digit options), English help text, no uucore
// localization, `--help`/`--version` long-only because GNU rejects `-h` and `-V`, and no
// `default_value("-")` for the operands (the core's `open_operands` reads stdin when there
// are none, and `head -1 -` must know that `-` is the stage input).
pub fn command() -> clap::Command {
    use options::*;
    let mut cmd = clap::Command::new("head")
        .about("Output the first part of files.")
        .override_usage("head [OPTION]... [FILE]...")
        // GNU's layout: usage, summary, options. clap's default puts the summary first.
        .help_template("{usage-heading} {usage}\n\n{about-with-newline}\n{options}\n{after-help}")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .args_override_self(true)
        .infer_long_args(true)
        .arg(count(
            BYTES,
            'c',
            BYTES,
            "print the first NUM bytes of each file; with the leading '-', \
                 print all but the last NUM bytes of each file",
        ))
        .arg(count(
            LINES,
            'n',
            LINES,
            "print the first NUM lines instead of the first 10; with the leading \
                 '-', print all but the last NUM lines of each file",
        ))
        .arg(
            Arg::new(PRESUME_INPUT_PIPE)
                .long(PRESUME_INPUT_PIPE)
                .alias(PRESUME_GNU)
                .action(ArgAction::SetTrue)
                .hide(true),
        )
        .arg(
            flag(QUIET, 'q', QUIET, "never print headers giving file names")
                .visible_alias("silent"),
        )
        .arg(flag(
            VERBOSE,
            'v',
            VERBOSE,
            "always print headers giving file names",
        ))
        .arg(flag(ZERO, 'z', ZERO, "line delimiter is NUL, not newline"))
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
            Arg::new(FILE)
                .action(ArgAction::Append)
                .num_args(0..)
                .value_parser(value_parser!(OsString)),
        )
        .after_help(
            "With no FILE, or when FILE is -, read standard input.\n\n\
             NUM may have a multiplier suffix: b 512, kB 1000, K 1024, MB 1000*1000, \
             M 1024*1024, GB 1000*1000*1000, G 1024*1024*1024, and so on for T, P, E, \
             Z, Y, R, Q. Binary prefixes can be used, too: KiB=K, MiB=M, and so on.\n\n\
             -NUM (obsolete) means the same as -n NUM, as in `head -2 file`; the letters \
             c, b, k, m, l, q, v, z may follow the digits with their old meanings.",
        );
    // GNU's optstring lists the digits, so `head f -1` is an option error, not an operand.
    for (n, d) in (b'0'..=b'9').enumerate() {
        cmd = cmd.arg(
            Arg::new(OBSOLETE[n])
                .short(d as char)
                .action(ArgAction::Set)
                .num_args(0..=1)
                .value_parser(value_parser!(OsString))
                .hide(true),
        );
    }
    cmd
}

/// Ids for GNU's digit options (their names never appear in a message).
const OBSOLETE: [&str; 10] = [
    "digit-0", "digit-1", "digit-2", "digit-3", "digit-4", "digit-5", "digit-6", "digit-7",
    "digit-8", "digit-9",
];

/// The text of `head --help` (stdout, exit 0) and of `head --version`. G11 asks for every
/// in-scope option to be listed; the wording follows GNU's usage and option rows.
pub fn help_text() -> String {
    let mut t = command().render_help().to_string();
    if !t.ends_with('\n') {
        t.push('\n');
    }
    t
}

pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Head as gvnix_applet_api::AppletImpl>::META)
}

/// How the option loop stopped.
#[derive(Debug)]
enum Stop {
    /// A glibc option error: printed with the `Try 'head --help'` line, exit 1.
    Usage(String),
    /// A count GNU refuses: one message, exit 1, no `Try` line.
    Refused(String),
}

/// The result of the replay: everything `head.c` keeps in its option loop.
#[derive(Debug)]
struct Scan {
    mode: Mode,
    quiet: bool,
    verbose: bool,
    zero: bool,
    presume: bool,
    display: Option<Display>,
    operands: Vec<OsString>,
    stopped: Option<Stop>,
}

/// `off_t`'s maximum: `head.c` refuses `-c -N` beyond it, after the option loop.
const OFF_T_MAX: u64 = i64::MAX as u64;

// upstream: src/uu/head/src/head.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`main`'s
// option loop and `Mode::from`), adapted to the core's getopt model (04 §2): the arguments
// are walked in glibc's order and each answer is GNU's exact text. clap's matches are not
// used: they cannot produce the wording or the exit status (see the note above). The core
// runs the same model over the arguments before `parse` is called; this replay is what
// turns the options into values, and it answers the same way (it also covers the obsolete
// expansion below, which the core never sees).
fn scan(args: &[OsString], table: &OptTable) -> Scan {
    let mut s = Scan {
        mode: Mode::default(),
        quiet: false,
        verbose: false,
        zero: false,
        presume: false,
        display: None,
        operands: Vec::new(),
        stopped: None,
    };
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        i += 1;
        let b = a.as_encoded_bytes();
        // glibc's own wording quotes the argument as typed; option text is ASCII, and a
        // non-UTF-8 argument is rejected below before that matters (NOTES.md).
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
            // upstream (and clap) can only spell this option without its leading dash;
            // GNU's long option is `-presume-input-pipe`, so the bare form is not one.
            if full == options::PRESUME_INPUT_PIPE {
                s.stopped = Some(Stop::Usage(format!("unrecognized option '{tok}'")));
                return s;
            }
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
                    if !apply_count(&mut s, &full, v) {
                        return s;
                    }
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
                    if !apply_count(&mut s, &full, v) {
                        return s;
                    }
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
            if c.is_ascii_digit() {
                // A digit of GNU's optstring outside the obsolete first argument:
                // `head.c`'s `default:` answers before the option has any value.
                s.stopped = Some(Stop::Usage(format!("invalid trailing option -- {c}")));
                return s;
            }
            match table.short(c) {
                None => {
                    s.stopped = Some(Stop::Usage(format!("invalid option -- '{c}'")));
                    return s;
                }
                Some(ValueKind::None) => {
                    if !apply_flag_bytes(&mut s, c) {
                        return s;
                    }
                    k += 1;
                }
                Some(ValueKind::Required | ValueKind::Optional) => {
                    let value: &[u8] = if k + 1 < cluster.len() {
                        // `-c5`, and `-c=5` is the value `=5` exactly as glibc reads it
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
                    if !apply_short(&mut s, c, value) {
                        return s;
                    }
                    break;
                }
            }
        }
    }
    s
}

/// Applies a no-value option reached by its long name; false ends the loop.
fn apply_flag(s: &mut Scan, long: &str) -> bool {
    use options::{HELP, PRESUME_GNU, QUIET, SILENT, VERBOSE, VERSION, ZERO};
    match long {
        QUIET | SILENT => {
            s.quiet = true;
            s.verbose = false;
        }
        VERBOSE => {
            s.verbose = true;
            s.quiet = false;
        }
        ZERO => s.zero = true,
        PRESUME_GNU => s.presume = true,
        HELP => {
            s.display = Some(Display::Help);
            return false;
        }
        VERSION => {
            s.display = Some(Display::Version);
            return false;
        }
        _ => {}
    }
    true
}

/// The same for a short option or a digit reached outside the obsolete form.
fn apply_flag_bytes(s: &mut Scan, c: char) -> bool {
    if c.is_ascii_digit() {
        // `head.c`'s `default:` for a digit of the optstring.
        s.stopped = Some(Stop::Usage(format!("invalid trailing option -- {c}")));
        return false;
    }
    match c {
        'q' => {
            s.quiet = true;
            s.verbose = false;
        }
        'v' => {
            s.verbose = true;
            s.quiet = false;
        }
        'z' => s.zero = true,
        _ => {}
    }
    true
}

/// `-c VALUE` / `-n VALUE` reached by its long name.
fn apply_count(s: &mut Scan, long: &str, value: &[u8]) -> bool {
    use options::*;
    let which = match long {
        BYTES => Which::Bytes,
        LINES => Which::Lines,
        // only `-c`/`-n` take a value, so this cannot be reached
        _ => return true,
    };
    apply(s, which, value)
}

/// The same for a short option.
fn apply_short(s: &mut Scan, c: char, value: &[u8]) -> bool {
    match c {
        'c' => apply(s, Which::Bytes, value),
        'n' => apply(s, Which::Lines, value),
        _ => apply_flag_bytes(s, c),
    }
}

/// Assigns a count, exactly where GNU does: the last of `-c`/`-n` wins, and a rejected
/// value ends the run there and then.
fn apply(s: &mut Scan, which: Which, value: &[u8]) -> bool {
    // `head.c`: `elide_from_end = (*optarg == '-'); if (elide_from_end) ++optarg;`.
    // `parse_gnu_count` strips the same single sign, and the message quotes what the size
    // parser was given — so the stripped `-` is not in it.
    let quoted = value.strip_prefix(b"-").unwrap_or(value);
    // A non-UTF-8 argument cannot be a count; the empty string says so in the right words.
    let text = std::str::from_utf8(value).unwrap_or("");
    match parse_gnu_count(text) {
        Ok(c) => {
            s.mode = match (which, c.sign) {
                (Which::Bytes, Sign::Minus) => Mode::AllButLastBytes(c.value),
                (Which::Bytes, _) => Mode::FirstBytes(c.value),
                (Which::Lines, Sign::Minus) => Mode::AllButLastLines(c.value),
                (Which::Lines, _) => Mode::FirstLines(c.value),
            };
            true
        }
        Err(e) => {
            s.stopped = Some(Stop::Refused(refused(which, quoted, e)));
            false
        }
    }
}

/// GNU's whole message for a rejected count: the option's name, the argument as the size
/// parser saw it, and the errno text when there is one.
fn refused(which: Which, value: &[u8], e: GnuParseError) -> String {
    let name = match which {
        Which::Bytes => "bytes",
        Which::Lines => "lines",
    };
    let mut m = format!(
        "invalid number of {name}: {}",
        quote_name(
            crate::platform::os_from_bytes(value).as_os_str(),
            QuoteStyle::Locale
        )
    );
    if e == GnuParseError::Overflow {
        m.push_str(": ");
        m.push_str(&e.to_string());
    }
    m
}

pub fn parse(m: &ArgMatches, c: &ParseCtx) -> Result<HeadArgs, UsageError> {
    // The values come from the replay below, not from clap (see the note above).
    let _ = m;
    let table = OptTable::new(&command());
    // GNU reads an obsolete `-NUM…` only as the first argument; expand it as upstream's
    // `arg_iterate` does, then let the normal loop handle the values it stands for.
    let mut expanded: Vec<OsString> = Vec::new();
    if let Some(first) = c.args.first() {
        match parse_obsolete(first) {
            Obsolete::No => {}
            Obsolete::Bad(b) => {
                return Err(UsageError::new(format!(
                    "invalid trailing option -- {}",
                    b as char
                )));
            }
            Obsolete::Options(o) => {
                expanded.extend(o);
                expanded.extend_from_slice(&c.args[1..]);
            }
        }
    }
    let args: &[OsString] = if expanded.is_empty() {
        &c.args
    } else {
        &expanded
    };
    let s = scan(args, &table);
    if let Some(stop) = s.stopped {
        return match stop {
            Stop::Usage(msg) => Err(UsageError::new(msg)),
            // A refused count: not a usage error — the reference prints one message and
            // exits 1, with nothing read and no `Try` line.
            // With `options_cut` (api-0.80, 04 §2) the core's getopt error is the one at
            // the *next* argument, and `head.c` refuses this count inside its option loop
            // (head.c:1039, head.c:1047 → lib/xdectoint.c:70 `error (EXIT_FAILURE, …)`),
            // so GNU prints this message and nothing else: return it, with no `Try` line
            // and GNU's exit code, and make no check of what follows the loop.
            Stop::Refused(msg) if c.options_cut => Err(UsageError::fatal(msg, 1)),
            Stop::Refused(msg) => Ok(HeadArgs {
                mode: Mode::default(),
                quiet: s.quiet,
                verbose: s.verbose,
                zero: s.zero,
                presume_input_pipe: s.presume,
                operands: s.operands,
                display: None,
                error: Some(msg),
            }),
        };
    }
    // `head.c` checks the `off_t` limit after the option loop and before any file
    // (head.c:1077-1081), as it decides `print_headers` (1072-1075) and picks the operand
    // list (1084-1086). All of that is after getopt, so with `options_cut` the core's
    // error comes first and none of it is checked: answer `Ok` (04 §2). Only the limit
    // check can report anything for head — the other two cannot fail (no operands means
    // stdin, `-q`/`-v` override, not conflict).
    let mut error = None;
    if !c.options_cut
        && let Mode::AllButLastBytes(n) = s.mode
        && n > OFF_T_MAX
    {
        error = Some(format!(
            "invalid number of bytes: ‘{n}’: Value too large for defined data type"
        ));
    }
    Ok(HeadArgs {
        mode: s.mode,
        quiet: s.quiet,
        verbose: s.verbose,
        zero: s.zero,
        presume_input_pipe: s.presume,
        operands: s.operands,
        display: s.display,
        error,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the core does: the getopt model first, then clap, then `parse` with the raw
    /// arguments in `ParseCtx`.
    fn parsed(argv: &[&str]) -> Result<HeadArgs, String> {
        let c = command();
        let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
        OptTable::new(&c)
            .validate(&raw)
            .map_err(|m| m.to_string())?;
        match c.try_get_matches_from(std::iter::once("head").chain(argv.iter().copied())) {
            Ok(m) => {
                let ctx = ParseCtx {
                    prog: "head".into(),
                    args: raw,
                    ..Default::default()
                };
                parse(&m, &ctx).map_err(|e| e.message)
            }
            Err(e) => Err(e.to_string()),
        }
    }

    fn a(argv: &[&str]) -> HeadArgs {
        parsed(argv).expect("parses")
    }

    fn m(argv: &[&str]) -> Mode {
        a(argv).mode
    }

    /// What the core does for an applet with `OPTIONS_IN_ORDER` (`registry.rs:217-234`): the
    /// getopt model runs first; when it fails at argument *k*, `parse()` is called on the
    /// arguments before *k* with `options_cut = true`, and an error it returns there is the
    /// one the user sees. Without a getopt error `parse()` sees everything and
    /// `options_cut` is false.
    fn core_parse(argv: &[&str]) -> Result<HeadArgs, UsageError> {
        let cmd = command();
        let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
        let (args, cut): (Vec<OsString>, bool) = match OptTable::new(&cmd).check_at(&raw) {
            Ok(_) => (raw, false),
            Err((at, _)) => (raw[..at].to_vec(), true),
        };
        let m = cmd
            .try_get_matches_from(
                std::iter::once(OsString::from("head")).chain(args.iter().cloned()),
            )
            .expect("clap takes the arguments before the option getopt failed on");
        let ctx = ParseCtx {
            prog: "head".into(),
            args,
            options_cut: cut,
            ..Default::default()
        };
        parse(&m, &ctx)
    }

    #[test]
    fn defaults_are_ten_lines_of_stdin() {
        let x = a(&[]);
        assert_eq!(x.mode, Mode::FirstLines(10));
        assert!(!x.quiet && !x.verbose && !x.zero && !x.presume_input_pipe);
        assert!(x.operands.is_empty());
        assert_eq!(x.error, None);
    }

    #[test]
    fn lines_and_bytes() {
        assert_eq!(m(&["-n", "3"]), Mode::FirstLines(3));
        assert_eq!(m(&["--lines", "3"]), Mode::FirstLines(3));
        assert_eq!(m(&["--lines=3"]), Mode::FirstLines(3));
        assert_eq!(m(&["-n3"]), Mode::FirstLines(3));
        assert_eq!(m(&["-n", "-2"]), Mode::AllButLastLines(2));
        assert_eq!(m(&["--lines=-2"]), Mode::AllButLastLines(2));
        assert_eq!(m(&["-c", "5"]), Mode::FirstBytes(5));
        assert_eq!(m(&["-c", "-5"]), Mode::AllButLastBytes(5));
        assert_eq!(m(&["-c+5"]), Mode::FirstBytes(5));
        // the last of -c/-n wins, as in `head.c`
        assert_eq!(m(&["-n", "3", "-c", "4"]), Mode::FirstBytes(4));
        assert_eq!(m(&["-c", "4", "-n", "3"]), Mode::FirstLines(3));
        assert_eq!(
            m(&["-n", "1", "-c", "1", "-n", "5", "-c", "kiB"]),
            Mode::FirstBytes(1024)
        );
        assert_eq!(m(&["--li", "2"]), Mode::FirstLines(2), "abbreviations");
    }

    #[test]
    fn suffixes_are_gnu_suffixes() {
        assert_eq!(m(&["-c", "1K"]), Mode::FirstBytes(1024));
        assert_eq!(m(&["-c", "1kB"]), Mode::FirstBytes(1000));
        assert_eq!(m(&["-c", "1b"]), Mode::FirstBytes(512));
        assert_eq!(m(&["-n", "010"]), Mode::FirstLines(10), "not octal");
        assert_eq!(m(&["-c", "- 3"]), Mode::AllButLastBytes(3));
        assert_eq!(m(&["-c", "0"]), Mode::FirstBytes(0));
        assert_eq!(
            m(&["-n", "18446744073709551615"]),
            Mode::FirstLines(u64::MAX)
        );
    }

    #[test]
    fn headers_and_delimiter() {
        assert!(a(&["-q"]).quiet);
        assert!(a(&["--quiet"]).quiet);
        assert!(a(&["--silent"]).quiet);
        assert!(a(&["-v"]).verbose);
        assert!(a(&["-q", "-v"]).verbose && !a(&["-q", "-v"]).quiet);
        assert!(!a(&["-v", "-q"]).verbose);
        assert!(a(&["-z"]).zero);
        assert!(a(&["-qv"]).verbose && !a(&["-qv"]).quiet);
        assert!(a(&["---presume-input-pipe"]).presume_input_pipe);
        assert_eq!(
            a(&["-n", "1", "-zv", "f"]).operands,
            vec![OsString::from("f")]
        );
    }

    #[test]
    fn operands_are_collected_like_gnu_getopt() {
        assert_eq!(
            a(&["a", "-n", "2", "b", "-", "--", "-x"]).operands,
            vec![
                OsString::from("a"),
                OsString::from("b"),
                OsString::from("-"),
                OsString::from("-x")
            ],
            "GNU permutes options past operands, and `--` ends the options"
        );
        assert_eq!(a(&["--"]).operands, Vec::<OsString>::new());
    }

    #[test]
    fn obsolete_form_only_as_the_first_argument() {
        assert_eq!(m(&["-5"]), Mode::FirstLines(5));
        assert_eq!(m(&["-5", "f"]), Mode::FirstLines(5));
        assert_eq!(m(&["-0"]), Mode::FirstLines(0));
        assert_eq!(m(&["-00005"]), Mode::FirstLines(5));
        assert_eq!(m(&["-1c"]), Mode::FirstBytes(1));
        assert_eq!(m(&["-2b"]), Mode::FirstBytes(1024));
        assert_eq!(m(&["-1k"]), Mode::FirstBytes(1024));
        assert_eq!(m(&["-5zv"]), Mode::FirstLines(5));
        assert!(a(&["-5zv"]).verbose && a(&["-5zv"]).zero);
        assert!(a(&["-5qz"]).zero && a(&["-5qz"]).quiet);
        assert_eq!(m(&["-5l"]), Mode::FirstLines(5));
        assert_eq!(m(&["-5kl"]), Mode::FirstLines(5120));
        assert_eq!(m(&["-5lk"]), Mode::FirstBytes(5120));
        // not the first argument, so not the obsolete form
        assert_eq!(
            parsed(&["f", "-1"]).unwrap_err(),
            "invalid trailing option -- 1"
        );
        assert_eq!(
            parsed(&["-n", "2", "-1"]).unwrap_err(),
            "invalid trailing option -- 1"
        );
    }

    #[test]
    fn bad_obsolete_letters() {
        assert_eq!(
            parsed(&["-5n", "f"]).unwrap_err(),
            "invalid trailing option -- n"
        );
        assert_eq!(
            parsed(&["-5x", "f"]).unwrap_err(),
            "invalid trailing option -- x"
        );
        // `-5` alone is still the obsolete form, and `-x` after it is GNU's error
        assert_eq!(parsed(&["-5", "-x"]).unwrap_err(), "invalid option -- 'x'");
    }

    #[test]
    fn refused_counts_have_no_try_line() {
        for (argv, want) in [
            (vec!["-c", "x"], "invalid number of bytes: ‘x’"),
            (vec!["-n", "5x"], "invalid number of lines: ‘5x’"),
            (vec!["-c", "1g"], "invalid number of bytes: ‘1g’"),
            (vec!["-c", "--3"], "invalid number of bytes: ‘-3’"),
            (vec!["-n", "-"], "invalid number of lines: ‘’"),
            (vec!["-c", "--", "f"], "invalid number of bytes: ‘-’"),
            (vec!["-c", "=5"], "invalid number of bytes: ‘=5’"),
            (
                vec!["-c", "1Z"],
                "invalid number of bytes: ‘1Z’: Value too large for defined data type",
            ),
            (
                vec!["-1000000000000000m", "f"],
                "invalid number of bytes: ‘1000000000000000m’: Value too large for defined data type",
            ),
            (
                vec!["-c", "18446744073709551616"],
                "invalid number of bytes: ‘18446744073709551616’: Value too large for defined data type",
            ),
        ] {
            let got = a(&argv);
            assert_eq!(got.error.as_deref(), Some(want), "{argv:?}");
            assert_eq!(got.mode, Mode::default(), "{argv:?} keeps the default");
        }
    }

    #[test]
    fn elided_bytes_beyond_off_t_max() {
        let x = a(&["-c", "-9223372036854775808"]);
        assert_eq!(
            x.error.as_deref(),
            Some(
                "invalid number of bytes: ‘9223372036854775808’: Value too large for defined data type"
            )
        );
        // lines have no such limit
        assert_eq!(
            m(&["-n", "-9223372036854775808"]),
            Mode::AllButLastLines(9223372036854775808)
        );
    }

    #[test]
    fn usage_errors_are_glibc() {
        for (argv, want) in [
            (vec!["-x"], "invalid option -- 'x'"),
            (
                vec!["--definitely-invalid"],
                "unrecognized option '--definitely-invalid'",
            ),
            (
                vec!["--ver"],
                "option '--ver' is ambiguous; possibilities: '--verbose' '--version'",
            ),
            (vec!["-n"], "option requires an argument -- 'n'"),
            (vec!["--bytes"], "option '--bytes' requires an argument"),
            (
                vec!["--quiet=1"],
                "option '--quiet' doesn't allow an argument",
            ),
            (vec!["--p"], "unrecognized option '--p'"),
            (
                vec!["--presume-input-pipe"],
                "unrecognized option '--presume-input-pipe'",
            ),
        ] {
            assert_eq!(parsed(&argv).unwrap_err(), want, "{argv:?}");
        }
    }

    #[test]
    fn help_and_version_end_the_option_loop() {
        assert_eq!(a(&["--help"]).display, Some(Display::Help));
        assert_eq!(a(&["--version"]).display, Some(Display::Version));
        assert_eq!(a(&["--help", "-c", "x"]).display, Some(Display::Help));
        // a refused count comes first, as glibc reaches it first
        assert_eq!(
            a(&["-c", "x", "--help"]).error.as_deref(),
            Some("invalid number of bytes: ‘x’")
        );
        assert_eq!(a(&["--help"]).operands, Vec::<OsString>::new());
    }

    #[test]
    fn numbers_that_are_too_large_for_the_machine_are_refused() {
        assert_eq!(
            a(&["-n", "116265256266241262252526"]).error.as_deref(),
            Some(
                "invalid number of lines: ‘116265256266241262252526’: Value too large for defined data type"
            )
        );
    }

    // --- api-0.80: `OPTIONS_IN_ORDER` (04 §2, "Value errors before a later getopt error")

    #[test]
    fn an_in_loop_value_error_is_reported_before_a_later_getopt_error() {
        // `head.c` refuses a `-c`/`-n` value inside its option loop (head.c:1039 for
        // `case 'c'`, head.c:1047 for `case 'n'`, both through `string_to_integer` at
        // head.c:911 → lib/xdectoint.c:70 `error (EXIT_FAILURE, …)`, which exits there), so
        // with the options cut the refused count is the error returned: GNU's exit code 1 and
        // no `Try` line. The same argument list *without* an operand still cuts (the
        // permuted operand is after the failing option).
        for (argv, want) in [
            (vec!["-n", "x", "-Q"], "invalid number of lines: ‘x’"),
            (vec!["-n", "x", "-c"], "invalid number of lines: ‘x’"),
            (vec!["-n", "x", "--bogus"], "invalid number of lines: ‘x’"),
            (vec!["f", "-n", "x", "-Q"], "invalid number of lines: ‘x’"),
            (vec!["--lines=x", "--bogus"], "invalid number of lines: ‘x’"),
            (vec!["-c", "x", "-Q"], "invalid number of bytes: ‘x’"),
            (vec!["-c", "x", "-n"], "invalid number of bytes: ‘x’"),
            (vec!["-c", "x", "--bogus"], "invalid number of bytes: ‘x’"),
        ] {
            let e = core_parse(&argv).unwrap_err();
            assert_eq!(e.message, want, "{argv:?}");
            assert_eq!(
                e.code,
                Some(1),
                "{argv:?}: GNU exits with EXIT_FAILURE from the loop"
            );
            assert!(!e.hint, "{argv:?}: a refused count prints no Try line");
        }
    }

    #[test]
    fn without_a_cut_the_same_value_error_is_carried_to_run() {
        // Nothing is cut (no getopt error), so the old shape is kept: the refusal is an
        // error record printed by `run.rs`, not a `UsageError`.
        for (argv, want) in [
            (vec!["-n", "x"], "invalid number of lines: ‘x’"),
            (vec!["-c", "x"], "invalid number of bytes: ‘x’"),
            (vec!["f", "-n", "x"], "invalid number of lines: ‘x’"),
        ] {
            let x = parsed(&argv).expect("no getopt error, so no cut");
            assert_eq!(x.error.as_deref(), Some(want), "{argv:?}");
        }
    }

    #[test]
    fn a_cut_returns_ok_for_what_gnu_checks_after_its_loop() {
        // head.c:1077-1081 (`! count_lines && elide_from_end && OFF_T_MAX < n_units`) comes
        // after the option loop, and so do the operand-count decisions at head.c:1072-1075
        // and head.c:1084-1086, which cannot report anything for head. With `-Q` last,
        // GNU's output is getopt's error, so the cut parse must answer `Ok` and carry no
        // error of its own.
        let x = core_parse(&["-c", "-9223372036854775808", "-Q"]).expect("Ok: the core reports -Q");
        assert_eq!(
            x.error, None,
            "the off_t limit is not checked before getopt reaches -Q"
        );
        assert_eq!(
            x.mode,
            Mode::AllButLastBytes(9223372036854775808),
            "only the reporting is skipped, not the parse"
        );
        // without the cut the same value reaches the post-loop check (see
        // `elided_bytes_beyond_off_t_max`)
        assert_eq!(
            parsed(&["-c", "-9223372036854775808"])
                .expect("parses")
                .error
                .as_deref(),
            Some(
                "invalid number of bytes: ‘9223372036854775808’: Value too large for defined data type"
            )
        );
        // `-Q` before the value cuts to nothing: the applet reports no error, so the core's
        // getopt message is what GNU prints (`head-order-getopt-wins-*`).
        for argv in [vec!["-Q", "-c", "x"], vec!["-Q", "-n", "x"]] {
            let e = core_parse(&argv).expect("the cut is empty, so Ok");
            assert_eq!(e.error, None, "{argv:?}");
            let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
            let (_, msg) = OptTable::new(&command()).check_at(&raw).err().unwrap();
            assert_eq!(msg, "invalid option -- 'Q'", "{argv:?}");
        }
    }
}
