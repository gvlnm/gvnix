use crate::upstream::options;
use crate::upstream::{NumberFormat, NumberingStyle, Settings, StyleError};
use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2), starting from upstream's `uu_app()`. 04 §2 asks for
// GNU's `long_options` order, because an ambiguous abbreviation lists the possibilities
// in that order. What is observable of `nl.c`'s table is the order inside each colliding
// prefix group, measured with `cargo xtask gnu-run nl -- <prefix>`:
//
//   --n → --no-renumber --number-separator --number-width --number-format
//   --s → --starting-line-number --section-delimiter
//   --h → --header-numbering --help
//
// `command()` and `LONG` below follow an order with exactly those three groups in that
// sequence (which is what the `nl-err-ambiguous` golden case checks); GNU's help text
// lists the options by their short letter, and clap prints them in declaration order:
//   -b, --body-numbering=STYLE — a (all), t (non-empty, default), n (none), pBRE
//   -d, --section-delimiter=CC — section delimiter (default `\:`)
//   -f, --footer-numbering=STYLE — footer style
//   -h, --header-numbering=STYLE — header style
//   -i, --line-increment=N — increment
//   -l, --join-blank-lines=N — group N empty lines
//   -n, --number-format=FMT — ln, rn, rz
//   -p, --no-renumber — don't reset at sections
//   -s, --number-separator=STR — separator (default TAB)
//   -v, --starting-line-number=N — start
//   -w, --number-width=N — width (default 6)
//   FILE… / `-` — operands; `-` is stdin, several operands are allowed
// `--help`/`--version` are long-only (`nl -h` is header-numbering, and GNU has no `-V`),
// declared as the `SetTrue` flags `help`/`version` so the core ends option processing the
// way glibc does (04 §2) — the pattern `fold`, `seq` and `uname` use.
//
// No option value is checked by clap: every value is taken as bytes and validated by
// `parse` in glibc's order, because GNU's messages and exit status are not clap's
// (`nl -w 0` is `invalid line number field width: ‘0’: Numerical result out of range` with
// exit 1 and **no** `Try 'nl --help'` line, while `nl -b q` does print one).

/// 04 §2: the core treats a `SetTrue` flag with one of these ids as glibc's
/// `--help`/`--version`.
pub use crate::upstream::options::{HELP, VERSION};

/// What a `--help`/`--version` option asks for. glibc prints it from inside the option
/// loop and exits, so it wins over anything after it and loses only to an error before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

#[derive(Clone, Debug)]
pub struct NlArgs {
    pub files: Vec<OsString>,
    pub settings: Settings,
    /// `--help`/`--version` requested: print and finish, without reading anything.
    pub display: Option<Display>,
}

/// Which option a value came from, because GNU's message names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opt {
    Body,
    Header,
    Footer,
    Width,
    Join,
    Start,
    Increment,
    Delimiter,
    Separator,
}

/// One option occurrence, in the order `getopt_long` would hand it to `nl.c`'s loop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event<'a> {
    Style(Opt, &'a [u8]),
    Format(&'a [u8]),
    Number(Opt, &'a [u8]),
    Text(Opt, &'a [u8]),
    NoRenumber,
    Display(bool),
}

/// `nl.c`' `long_options`, in its order: the name and the option character.
const LONG: &[(&str, char)] = &[
    (options::BODY_NUMBERING, 'b'),
    (options::FOOTER_NUMBERING, 'f'),
    (options::HEADER_NUMBERING, 'h'),
    (options::JOIN_BLANK_LINES, 'l'),
    (options::LINE_INCREMENT, 'i'),
    (options::NO_RENUMBER, 'p'),
    (options::NUMBER_SEPARATOR, 's'),
    (options::NUMBER_WIDTH, 'w'),
    (options::NUMBER_FORMAT, 'n'),
    (options::STARTING_LINE_NUMBER, 'v'),
    (options::SECTION_DELIMITER, 'd'),
    (HELP, '?'),
    (VERSION, 'V'),
];

/// The option characters of GNU's optstring `"b:d:f:h:i:l:n:ps:v:w:"` that take a value.
fn value_of_short(c: u8) -> Option<char> {
    match c {
        b'b' | b'd' | b'f' | b'h' | b'i' | b'l' | b'n' | b's' | b'v' | b'w' => Some(c as char),
        _ => None,
    }
}

fn event_for(c: char, v: &[u8]) -> Option<Event<'_>> {
    let style = |o| Some(Event::Style(o, v));
    match c {
        'b' => style(Opt::Body),
        'h' => style(Opt::Header),
        'f' => style(Opt::Footer),
        'n' => Some(Event::Format(v)),
        'w' => Some(Event::Number(Opt::Width, v)),
        'l' => Some(Event::Number(Opt::Join, v)),
        'v' => Some(Event::Number(Opt::Start, v)),
        'i' => Some(Event::Number(Opt::Increment, v)),
        'd' => Some(Event::Text(Opt::Delimiter, v)),
        's' => Some(Event::Text(Opt::Separator, v)),
        _ => None,
    }
}

/// `nl.c`' option loop, replayed over the raw arguments in glibc's order.
///
/// Why not `ArgMatches`: three things are getopt's, not clap's. An option **value may
/// begin with `-`** (`nl -v -10` starts at −10, `nl -s -x` separates with `-x`), repeated
/// options simply overwrite (`nl -ba -bt` uses `t`, upstream issue #9132), and a bad value
/// is answered **where it is met** — `nl.c` prints from inside the loop, in argv order,
/// and the two kinds differ only in what happens after printing: `error (EXIT_FAILURE, …)`
/// ends the program at once, `error (0, 0, …); ok = false;` lets the loop read on and
/// fails later at `if (!ok) usage (EXIT_FAILURE)` (nl.c:578-579), which is what prints
/// the `Try` line. Measured with `cargo xtask gnu-run nl`; `main`'s `switch (c)` is the
/// source, and `parse` below follows it check by check (../NOTES.md cites every one).
pub fn option_events(args: &[OsString]) -> Vec<Event<'_>> {
    // The value of an option whose argument is the next token, or `None` at the end of the
    // arguments (the core reports that as `requires an argument` before `parse` runs).
    let next = |k: usize| args.get(k).map(|a| a.as_encoded_bytes());
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let b = args[i].as_encoded_bytes();
        if b == b"--" {
            break; // end of options: everything after is a file name
        }
        if b.len() < 2 || b[0] != b'-' {
            i += 1;
            continue; // an operand: glibc permutes and keeps looking for options
        }
        if b[1] == b'-' {
            let (name, rest) = match b.iter().position(|&c| c == b'=') {
                Some(k) => (&b[..k], Some(&b[k + 1..])),
                None => (b, None),
            };
            let Some(c) = long_option(name) else {
                i += 1;
                continue; // unknown or ambiguous: the core's usage error comes first
            };
            let (val, used_next) = match rest {
                Some(v) => (Some(v), false),
                None => (next(i + 1), true),
            };
            match c {
                '?' => {
                    out.push(Event::Display(true));
                    break;
                }
                'V' => {
                    out.push(Event::Display(false));
                    break;
                }
                'p' => out.push(Event::NoRenumber),
                _ => {
                    if let Some(v) = val
                        && let Some(ev) = event_for(c, v)
                    {
                        out.push(ev);
                    }
                    if used_next {
                        i += 1; // the value was an argument, not an option
                    }
                }
            }
            i += 1;
            continue;
        }
        // a short-option token, scanned left to right as `getopt_long` does
        let mut j = 1;
        while j < b.len() {
            let c = b[j] as char;
            if c == 'p' {
                out.push(Event::NoRenumber);
                j += 1;
                continue;
            }
            let Some(opt) = value_of_short(b[j]) else {
                break; // unknown option character: the core's usage error comes first
            };
            let (val, used_rest) = if b.len() > j + 1 {
                (Some(&b[j + 1..]), true)
            } else {
                (next(i + 1), false)
            };
            if let Some(v) = val
                && let Some(ev) = event_for(opt, v)
            {
                out.push(ev);
            }
            if !used_rest {
                i += 1; // the value was the next argument
            }
            break;
        }
        i += 1;
    }
    out
}

/// glibc matches a long option on any unambiguous prefix; the core has already checked
/// that this one is unique, so the first hit is the right one.
fn long_option(name: &[u8]) -> Option<char> {
    LONG.iter()
        .find(|(n, _)| name.len() > 2 && name[1] == b'-' && name[2..].starts_with(n.as_bytes()))
        .or_else(|| {
            LONG.iter().find(|(n, _)| {
                name.len() > 2 && name[1] == b'-' && n.as_bytes().starts_with(&name[2..])
            })
        })
        .map(|(_, c)| *c)
}

/// upstream: src/uu/nl/src/nl.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uu_app`),
/// adapted as marked in `../UPSTREAM.md`: GNU's `long_options` order and English help text
/// instead of uucore's localization, no clap-parsed values (see the note at the top of this
/// file), and long-only `--help`/`--version` because `-h` and `-v` are `nl`'s own.
pub fn command() -> clap::Command {
    use options::*;
    let value = |id: &'static str, short: char, name: &'static str, help: &'static str| {
        Arg::new(id)
            .short(short)
            .long(id)
            .help(help)
            .value_name(name)
            .allow_hyphen_values(true) // GNU: `nl -v -10`, `nl -s -x`
            .value_parser(value_parser!(OsString))
    };
    clap::Command::new("nl")
        .about("Number lines of files.")
        .override_usage("nl [OPTION]... [FILE]...")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .infer_long_args(true)
        .args_override_self(true)
        .arg(value(
            BODY_NUMBERING,
            'b',
            "STYLE",
            "number all lines ('a'), no lines ('n'), non-empty lines ('t', the default), \
             or lines matching 'pBRE'",
        ))
        .arg(value(
            FOOTER_NUMBERING,
            'f',
            "STYLE",
            "same as -b for footer lines",
        ))
        .arg(value(
            HEADER_NUMBERING,
            'h',
            "STYLE",
            "same as -b for header lines",
        ))
        .arg(value(
            JOIN_BLANK_LINES,
            'l',
            "NUMBER",
            "only number every NUMBER-th of successive blank lines",
        ))
        .arg(value(
            LINE_INCREMENT,
            'i',
            "NUMBER",
            "line number increment",
        ))
        .arg(
            Arg::new(NO_RENUMBER)
                .short('p')
                .long(NO_RENUMBER)
                .action(ArgAction::SetTrue)
                .help("preserve line numbers across sections; no resetting at section start"),
        )
        .arg(value(
            NUMBER_SEPARATOR,
            's',
            "STRING",
            "append STRING after each line number; default is TAB",
        ))
        .arg(value(
            NUMBER_WIDTH,
            'w',
            "NUMBER",
            "line number field width; default is 6",
        ))
        .arg(value(
            NUMBER_FORMAT,
            'n',
            "FORMAT",
            "number in columns using 'ln' (left), 'rn' (right, the default), \
             or 'rz' (right, with leading zeroes)",
        ))
        .arg(value(
            STARTING_LINE_NUMBER,
            'v',
            "NUMBER",
            "line number of first line",
        ))
        .arg(value(
            SECTION_DELIMITER,
            'd',
            "CC",
            "use CC instead of '\\:' to delimit header, body, and footer sections",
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
            Arg::new(FILE)
                .hide(true)
                .action(ArgAction::Append)
                .value_parser(value_parser!(OsString)),
        )
}

/// The walk, and what it returns (api-0.81, 04 §2 "Errors GNU prints and reads on").
///
/// `errors` are the messages `nl.c`' loop has printed and read on, in the order it printed
/// them. A check the reference makes with `error (0, 0, …); ok = false;` — a style name
/// (nl.c:501, 509, 517) or a format name (nl.c:553-556) it does not know — is
/// `UsageError::deferred`: the walk continues and the whole list is returned with
/// `UsageError::chain` when the walk ends, with or without `ctx.options_cut`. A check that
/// ends the program where it is met — a numeric value (`xdectoimax` → lib/xdectoint.c:70
/// `error (err_exit ? err_exit : EXIT_FAILURE, …)`, nl.c:523-525/528-530/535-537/542-544)
/// or a `pBRE` that does not compile (nl.c:268, reached from nl.c:499, 507, 515) — is
/// pushed as `UsageError::fatal(msg, 1)` and the chain is returned at once: the walk stops
/// where the reference's loop does. The core interleaves these with its own getopt errors
/// and prints them counted, so a prefix parse must repeat the whole chain (04 §2).
pub fn parse(m: &clap::ArgMatches, ctx: &ParseCtx) -> Result<NlArgs, UsageError> {
    let mut settings = Settings::default();
    let mut display = None;
    let mut errors: Vec<UsageError> = Vec::new();
    for ev in option_events(&ctx.args) {
        match ev {
            Event::Display(help) => {
                display = Some(if help {
                    Display::Help
                } else {
                    Display::Version
                });
                break;
            }
            Event::Style(which, v) => match NumberingStyle::parse(v) {
                Ok(style) => match which {
                    Opt::Body => settings.body_numbering = style,
                    Opt::Header => settings.header_numbering = style,
                    Opt::Footer => settings.footer_numbering = style,
                    _ => {}
                },
                // A style name the reference does not know: printed *inside* the loop
                // with `error (0, 0, …)` and the loop reads on (nl.c:501-503, 509-511,
                // 517-519); the program fails only at `if (!ok) usage (EXIT_FAILURE)`
                // after the loop (nl.c:578-579), which is what prints the `Try` line.
                // So: deferred (api-0.81), kept in order with any later one, and the
                // `Try` line comes from the chain's last entry.
                Err(StyleError::InvalidStyle) => {
                    errors.push(UsageError::deferred(format!(
                        "invalid {} numbering style: {}",
                        gnu_name(which),
                        quote_value(v)
                    )));
                }
                // A `pBRE` that does not compile: `build_type_arg` ends the program with
                // `error (EXIT_FAILURE, 0, …)` (nl.c:268, reached from nl.c:499, 507,
                // 515) — one message, exit 1, no `Try` line, nothing after it is read.
                // The walk ends at once; the messages already collected stay in front of
                // it (`UsageError::chain`), which is the reference's order.
                Err(StyleError::InvalidRegex(message)) => {
                    return Err(chain_with(errors, UsageError::fatal(message, 1)));
                }
            },
            // A format name: print-and-continue like the styles (nl.c:553-556, `usage`
            // after the loop at nl.c:578-579) — deferred, with the `Try` line.
            Event::Format(v) => match NumberFormat::from_name(v) {
                Some(fmt) => settings.number_format = fmt,
                None => {
                    errors.push(UsageError::deferred(format!(
                        "invalid line numbering format: {}",
                        quote_value(v)
                    )));
                }
            },
            Event::Number(which, v) => match check_number(which, v) {
                Ok(n) => match which {
                    Opt::Width => settings.number_width = n as usize,
                    Opt::Join => settings.join_blank_lines = n as u64,
                    Opt::Start => settings.starting_line_number = n,
                    Opt::Increment => settings.line_increment = n,
                    _ => {}
                },
                // A numeric value out of the option's range or not a number at all:
                // `xdectoimax` ends the program from inside the loop (nl.c:523-525 `-v`,
                // 528-530 `-i`, 535-537 `-l`, 542-544 `-w` → lib/xdectoint.c:70
                // `error (err_exit ? err_exit : EXIT_FAILURE, …)`; `nl.c` passes
                // `err_exit = 0`): one message, exit 1, no `Try` line, and the loop
                // never reaches the next option. Fatal in the chain.
                Err(message) => {
                    return Err(chain_with(errors, UsageError::fatal(message, 1)));
                }
            },
            Event::Text(Opt::Delimiter, v) => settings.section_delimiter = delimiter(v),
            Event::Text(Opt::Separator, v) => settings.number_separator = v.to_vec(),
            Event::Text(..) => {}
            Event::NoRenumber => settings.renumber = false,
        }
    }
    // The walk is over: what the reference printed while reading the options, all of it
    // (04 §2: "return the WHOLE chain every time"; the core calls `parse` on longer
    // prefixes and counts what it already printed). With `ctx.options_cut` there is
    // nothing else to skip — `nl.c` reports nothing after its loop but
    // `usage (EXIT_FAILURE)` (nl.c:578-579), the core's own path, and no FILE is an
    // error (nl.c:609-613 reads stdin when there is none).
    if let Some(e) = UsageError::chain(errors) {
        return Err(e);
    }
    Ok(NlArgs {
        files: m
            .get_many::<OsString>(crate::upstream::options::FILE)
            .map(|v| v.cloned().collect())
            .unwrap_or_default(),
        settings,
        display,
    })
}

/// GNU's name of the option in its own messages.
fn gnu_name(which: Opt) -> &'static str {
    match which {
        Opt::Body => "body",
        Opt::Header => "header",
        Opt::Footer => "footer",
        Opt::Width => "line number field width",
        Opt::Join => "line number of blank lines",
        Opt::Start => "starting line number",
        Opt::Increment => "line number increment",
        Opt::Delimiter | Opt::Separator => "option",
    }
}

/// GNU's `quote()` of an option argument. The error channel is text, so an argument that
/// is not valid UTF-8 is quoted lossily; its bytes are still used as bytes everywhere
/// else (number parsing, the regex, the separator).
fn quote_value(v: &[u8]) -> String {
    // lint: allow(lossy) an error message only
    quote_arg(&String::from_utf8_lossy(v))
}

/// GNU's `set_section_delimiter`: a single **byte** gets `:` appended (`-d a` is `a:`);
/// any other value is used whole (`-dabc` treats a line of `abcabcabc` as a header,
/// measured with `cargo xtask gnu-run nl`). Upstream counts characters instead, which
/// makes `-dä` behave differently from GNU (`../UPSTREAM.md`, "Upstream bugs found").
fn delimiter(v: &[u8]) -> Vec<u8> {
    match v {
        [] => Vec::new(),
        [c] => vec![*c, b':'],
        _ => v.to_vec(),
    }
}

/// The range each numeric option allows, and which errno GNU reports for the two ways out
/// of it. Measured against the pinned binary:
///
/// | value | reference |
/// |---|---|
/// | `-w 0`, `-w -1`, `-l 0`, `-l -1` | `…: Numerical result out of range` (ERANGE) |
/// | `-w 2147483648`, `-l 9223372036854775808`, `-v 99999999999999999999`, `-v -9223372036854775809` | `…: Value too large for defined data type` (EOVERFLOW) |
/// | `abc`, `5x`, `1e3`, `0x10`, `5 `, ``, `-` | the message alone, no errno text |
/// | ` 5`, `+5`, `0005`, `\t5` | accepted (C's `strtol` skips leading blanks and takes a `+`) |
///
/// So `-w` is `1..=INT_MAX`, `-l` is `1..=INTMAX_MAX`, and `-v`/`-i` are the whole of
/// `intmax_t`; a value below the minimum of an unsigned option is ERANGE, anything else
/// outside its range is EOVERFLOW.
struct NumRange {
    min: i128,
    max: i128,
    /// The errno reported for a value below `min`: ERANGE for the two unsigned options,
    /// EOVERFLOW for the two signed ones (where "below" can only mean "not a number
    /// `intmax_t` holds").
    below: i32,
}

const ERANGE: i32 = 34;
const EOVERFLOW: i32 = 75;

fn num_range(which: Opt) -> NumRange {
    match which {
        Opt::Width => NumRange {
            min: 1,
            max: i32::MAX as i128,
            below: ERANGE,
        },
        Opt::Join => NumRange {
            min: 1,
            max: i64::MAX as i128,
            below: ERANGE,
        },
        _ => NumRange {
            min: i64::MIN as i128,
            max: i64::MAX as i128,
            below: EOVERFLOW,
        },
    }
}

/// The text of one of the numeric options, checked the way `xdectoimax`/`xstrtoumax`
/// check it, and returning GNU's whole message (the option's name, the quoted argument,
/// and the errno text when there is one).
fn check_number(which: Opt, v: &[u8]) -> Result<i64, String> {
    let illegal = |errno: Option<i32>| {
        let mut message = format!("invalid {}: {}", gnu_name(which), quote_value(v));
        if let Some(code) = errno {
            // GNU writes the errno with `error (0, errno, …)`; the text comes from the C
            // library, as it does there.
            message.push_str(&format!(
                ": {}",
                error_text(&std::io::Error::from_raw_os_error(code))
            ));
        }
        message
    };
    let r = num_range(which);
    // C's `strtol`: leading white space, an optional sign, decimal digits, and nothing
    // after them. The value is kept in `i128` and saturates, so that an arbitrarily long
    // digit string costs time but no memory beyond the argument (08 §2).
    let s = String::from_utf8_lossy(v); // lint: allow(lossy) numeric text only; see quote_value
    let t = s.trim_start_matches([' ', '\t', '\n', '\r', '\u{b}', '\u{c}']);
    let (neg, digits) = match t.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(illegal(None));
    }
    let mut value: i128 = 0;
    for d in digits.bytes().map(|b| i128::from(b - b'0')) {
        value = value.saturating_mul(10).saturating_add(d);
        if value > r.max + 1 {
            break; // far outside any range: the exact value cannot matter
        }
    }
    let value = if neg { -value } else { value };
    if value < r.min {
        return Err(illegal(Some(r.below)));
    }
    if value > r.max {
        return Err(illegal(Some(EOVERFLOW)));
    }
    Ok(value as i64)
}

/// `UsageError::chain` of `errors` with `last` appended: the messages `nl.c`' loop
/// printed and read on, then the check that ends the program where it is met. Written
/// out instead of calling `chain` and unwrapping it: `chain` answers `None` for an
/// empty list (`errors.rs:44`), which cannot happen with `last` in it, and 07 §2 keeps
/// `unwrap` out of applet code.
fn chain_with(errors: Vec<UsageError>, last: UsageError) -> UsageError {
    let all: Vec<UsageError> = errors
        .iter()
        .cloned()
        .chain(std::iter::once(last.clone()))
        .collect();
    match UsageError::chain(all) {
        Some(e) => e,
        None => last,
    }
}

/// The text of `nl --help` (stdout, exit 0): clap's rendering of `command()`, whose
/// option rows are GNU's. G11 checks that every in-scope option appears here.
pub fn help_text() -> String {
    command().render_help().to_string()
}

/// The text of `nl --version` (stdout, exit 0). GNU prints its package and copyright;
/// gvnix names itself, as the `seq`, `uname` and `fold` applets do.
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Nl as gvnix_applet_api::AppletImpl>::META)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the core does: clap first, then `parse` with the raw arguments in `ParseCtx`.
    fn parsed(argv: &[&str]) -> Result<NlArgs, String> {
        let c = command();
        match c.try_get_matches_from(std::iter::once("nl").chain(argv.iter().copied())) {
            Ok(m) => {
                let ctx = ParseCtx {
                    prog: "nl".into(),
                    args: argv.iter().map(OsString::from).collect(),
                    ..Default::default()
                };
                parse(&m, &ctx).map_err(|e| e.message)
            }
            Err(e) => Err(e.to_string()),
        }
    }

    fn a(argv: &[&str]) -> NlArgs {
        parsed(argv).expect("parses")
    }

    fn s(argv: &[&str]) -> Settings {
        a(argv).settings
    }

    /// The whole `UsageError` `parse` returns for `argv` (clap takes all of them): a
    /// chain is asserted by its `messages()` in the reference's order and by `deferred`,
    /// `code` and `hint` of its last entry — that is what the core prints and what
    /// decides whether the option loop ends (`crates/gvnix-applet-api/src/registry.rs:277-
    /// 336`). With `cut`, the same walk is asked as the core asks it for the arguments
    /// before a getopt error (`options_cut`).
    fn fail_(argv: &[&str], cut: bool) -> UsageError {
        let m = command()
            .try_get_matches_from(
                std::iter::once("nl".into()).chain(argv.iter().map(OsString::from)),
            )
            .expect("clap takes these arguments");
        let ctx = ParseCtx {
            prog: "nl".into(),
            args: argv.iter().map(OsString::from).collect(),
            options_cut: cut,
            ..Default::default()
        };
        parse(&m, &ctx).unwrap_err()
    }

    fn fail(argv: &[&str]) -> UsageError {
        fail_(argv, false)
    }

    /// Every message of one error, in order, as the core prints them.
    fn msgs(e: &UsageError) -> Vec<String> {
        e.messages().map(str::to_string).collect()
    }

    fn numbered(st: &Settings) -> bool {
        matches!(st.body_numbering, NumberingStyle::All)
    }

    #[test]
    fn defaults_match_the_spec_card() {
        let x = a(&[]);
        assert!(x.files.is_empty());
        assert!(x.display.is_none());
        let st = x.settings;
        assert_eq!(st.section_delimiter, b"\\:");
        assert_eq!(st.number_separator, b"\t");
        assert_eq!(
            (
                st.starting_line_number,
                st.line_increment,
                st.join_blank_lines
            ),
            (1, 1, 1)
        );
        assert_eq!(st.number_width, 6);
        assert!(st.renumber, "-p is off unless asked for");
        assert!(matches!(st.body_numbering, NumberingStyle::NonEmpty));
        assert!(matches!(st.header_numbering, NumberingStyle::None));
        assert!(matches!(st.footer_numbering, NumberingStyle::None));
        assert!(matches!(st.number_format, NumberFormat::Right));
    }

    fn style_name(st: &Settings) -> &'static str {
        match st.body_numbering {
            NumberingStyle::All => "all",
            NumberingStyle::NonEmpty => "nonempty",
            NumberingStyle::None => "none",
            NumberingStyle::Regex(_) => "regex",
        }
    }

    #[test]
    fn every_numbering_style_in_every_spelling() {
        // every spelling glibc accepts: attached, separate, `=`, and abbreviated
        for (short, long) in [("-b", "--body-numbering")] {
            for (v, want) in [
                ("a", "all"),
                ("t", "nonempty"),
                ("n", "none"),
                ("p^x", "regex"),
            ] {
                for argv in [format!("{short}{v}"), format!("{long}={v}")] {
                    let st = s(&[argv.as_str()]);
                    assert_eq!(style_name(&st), want, "{argv}");
                }
                let st = s(&[short, v]);
                assert_eq!(style_name(&st), want, "{short} {v}");
                let st = s(&[long, v]);
                assert_eq!(style_name(&st), want, "{long} {v}");
            }
            let st = s(&[short, "a"]);
            assert!(numbered(&st), "{short} a");
            // `-b=a` is the value `=a`, exactly as getopt hands it over
            assert_eq!(
                parsed(&[&format!("{short}=a")]).err().as_deref(),
                Some("invalid body numbering style: ‘=a’")
            );
        }
        for f in ["-h", "--header-numbering=a"] {
            assert!(
                matches!(s(&[f, "a"]).header_numbering, NumberingStyle::All),
                "{f}"
            );
        }
        for f in ["-f", "--footer-numbering=a"] {
            assert!(
                matches!(s(&[f, "a"]).footer_numbering, NumberingStyle::All),
                "{f}"
            );
        }
        // only the first character is a style (GNU), and the last value wins
        assert!(numbered(&s(&["-b", "azzz"])));
        assert!(!matches!(
            s(&["-ba", "-bt"]).body_numbering,
            NumberingStyle::All
        ));
        // a bad style is a usage error, with GNU's wording
        assert_eq!(
            parsed(&["-bq"]).err(),
            Some("invalid body numbering style: ‘q’".into())
        );
        assert_eq!(
            parsed(&["--header-numbering=q"]).err(),
            Some("invalid header numbering style: ‘q’".into())
        );
        assert_eq!(
            parsed(&["-fq"]).err(),
            Some("invalid footer numbering style: ‘q’".into())
        );
    }

    #[test]
    fn a_bad_regex_ends_the_walk_where_it_is_met() {
        // `build_type_arg` prints glibc's own words with `error (EXIT_FAILURE, 0, …)`
        // (nl.c:268, reached from the loop's `case 'h'`/`'b'`/`'f'` at nl.c:499, 507,
        // 515) and the program is over: one message, exit 1, no `Try` line. It is a
        // `UsageError::fatal`, not a value carried to `run` any more (api-0.81).
        for (argv, want) in [
            (vec!["-bp["], "Invalid regular expression"),
            (vec!["-bpa\\"], "Trailing backslash"),
            (vec!["-hp\\("], "Unmatched ( or \\("),
        ] {
            let e = fail(&argv);
            assert_eq!(msgs(&e), vec![want], "{argv:?}");
            assert_eq!(e.code, Some(1), "{argv:?}: EXIT_FAILURE inside the loop");
            assert!(
                !e.hint && !e.deferred,
                "{argv:?}: no Try line, and no reading on"
            );
        }
    }

    #[test]
    fn number_formats() {
        for (v, f) in [("ln", "left"), ("rn", "right"), ("rz", "rightzero")] {
            for arg in [format!("-n{v}"), format!("--number-format={v}")] {
                let got = match s(&[&arg]).number_format {
                    NumberFormat::Left => "left",
                    NumberFormat::Right => "right",
                    NumberFormat::RightZero => "rightzero",
                };
                assert_eq!(got, f, "{arg}");
            }
        }
        assert_eq!(
            parsed(&["-nzz"]).err(),
            Some("invalid line numbering format: ‘zz’".into())
        );
        assert_eq!(
            parsed(&["--number-format=lnx"]).err(),
            Some("invalid line numbering format: ‘lnx’".into())
        );
        assert!(matches!(
            s(&["-nln", "-nrn"]).number_format,
            NumberFormat::Right
        ));
    }

    #[test]
    fn numeric_options_take_gnus_ranges_and_messages() {
        assert_eq!(s(&["-w", "1"]).number_width, 1);
        assert_eq!(s(&["--number-width=2147483647"]).number_width, 2147483647);
        assert_eq!(s(&["-w", " 5"]).number_width, 5);
        assert_eq!(s(&["-w", "+5"]).number_width, 5);
        assert_eq!(s(&["-w", "0005"]).number_width, 5);
        assert_eq!(s(&["-w", "3", "-w", "8"]).number_width, 8);
        // no C suffixes or bases: `-l 0x10` and `-v 1e3` are plain invalid values
        assert_eq!(
            msgs(&fail(&["-l", "0x10"])),
            vec!["invalid line number of blank lines: ‘0x10’"],
            "no errno text for a value that is not a number (xdectoint.c:70 with errno=0)",
        );
        assert_eq!(s(&["-v", "-10"]).starting_line_number, -10);
        assert_eq!(s(&["-v", "0"]).starting_line_number, 0);
        assert_eq!(s(&["-i", "-10"]).line_increment, -10);
        assert_eq!(s(&["-i", "0"]).line_increment, 0);
        assert_eq!(s(&["--join-blank-lines=2"]).join_blank_lines, 2);
        assert_eq!(
            s(&["-v", "9223372036854775807"]).starting_line_number,
            i64::MAX
        );
        assert_eq!(
            s(&["-v", "-9223372036854775808"]).starting_line_number,
            i64::MIN
        );
        for (arg, want) in [
            (
                "-w0",
                "invalid line number field width: ‘0’: Numerical result out of range",
            ),
            (
                "-w-1",
                "invalid line number field width: ‘-1’: Numerical result out of range",
            ),
            (
                "-w2147483648",
                "invalid line number field width: ‘2147483648’: Value too large for defined data type",
            ),
            ("-winvalid", "invalid line number field width: ‘invalid’"),
            (
                "-l0",
                "invalid line number of blank lines: ‘0’: Numerical result out of range",
            ),
            (
                "-l9223372036854775808",
                "invalid line number of blank lines: ‘9223372036854775808’: Value too large for defined data type",
            ),
            ("-lx", "invalid line number of blank lines: ‘x’"),
            ("-vx", "invalid starting line number: ‘x’"),
            (
                "-v99999999999999999999",
                "invalid starting line number: ‘99999999999999999999’: Value too large for defined data type",
            ),
            (
                "-v-9223372036854775809",
                "invalid starting line number: ‘-9223372036854775809’: Value too large for defined data type",
            ),
            ("-ix", "invalid line number increment: ‘x’"),
            ("-i5x", "invalid line number increment: ‘5x’"),
        ] {
            let e = fail(&[arg]);
            assert_eq!(msgs(&e), vec![want], "{arg}");
            assert_eq!(e.code, Some(1), "{arg}: xdectoint.c:70 exits there");
            assert!(
                !e.hint && !e.deferred,
                "{arg}: no Try line, the loop does not read on"
            );
        }
        // a numeric failure prints no `Try` line (the reference exits inside its loop), and
        // a value may start with `-`: the whole next token is the value (getopt, not clap)
        assert_eq!(
            msgs(&fail(&["-w", "-1"])),
            vec!["invalid line number field width: ‘-1’: Numerical result out of range",],
            "-1 is the value of -w, and below its range is ERANGE",
        );
        assert_eq!(s(&["-s", "-x"]).number_separator, b"-x");
    }

    #[test]
    fn text_options_take_bytes() {
        assert_eq!(s(&["-d", "abc"]).section_delimiter, b"abc");
        assert_eq!(s(&["--section-delimiter=x"]).section_delimiter, b"x:");
        assert_eq!(s(&["-d", ""]).section_delimiter, b"");
        assert_eq!(s(&["-d", "ä"]).section_delimiter, "ä".as_bytes()); // GNU counts bytes
        assert_eq!(s(&["-d", ":", "-d", "|"]).section_delimiter, b"|:");
        assert_eq!(s(&["-s", ":-:"]).number_separator, b":-:");
        assert_eq!(s(&["-s", ""]).number_separator, b"");
        assert_eq!(s(&["--number-separator=x"]).number_separator, b"x");
    }

    #[test]
    fn no_renumber() {
        assert!(!s(&["-p"]).renumber);
        assert!(!s(&["--no-renumber"]).renumber);
        assert!(s(&[]).renumber);
    }

    #[test]
    fn errors_are_answered_in_gnus_order_and_the_walk_stops_where_its_loop_does() {
        // measured: `nl -b q -w x` prints the style *and* the width — the style name is
        // print-and-continue (nl.c:501-503), the width ends the program inside the loop
        // (nl.c:542-544 → lib/xdectoint.c:70) — while `nl -w x -b q` prints only the
        // width: the reference's loop never reaches the style.
        assert_eq!(
            msgs(&fail(&["-bq", "-wx"])),
            vec![
                "invalid body numbering style: ‘q’",
                "invalid line number field width: ‘x’",
            ],
        );
        assert_eq!(
            msgs(&fail(&["-wx", "-bq"])),
            vec!["invalid line number field width: ‘x’"],
            "the walk ends where the reference's loop does",
        );
        // `--help` prints where it is met, and an error before it wins
        assert_eq!(a(&["--help"]).display, Some(Display::Help));
        assert_eq!(a(&["-w", "5", "--version"]).display, Some(Display::Version));
        assert_eq!(a(&["--hel"]).display, Some(Display::Help), "abbreviated");
        assert_eq!(a(&["-ba", "--help", "-bp["]).display, Some(Display::Help));
        assert_eq!(
            msgs(&fail(&["-bp[", "--help"])),
            vec!["Invalid regular expression"],
            "the fatal regex error is where GNU stops: its help after it never prints",
        );
    }

    // --- api-0.81: `GETOPT_CONTINUES` (04 §2, "Errors GNU prints and reads on")
    //
    // The core calls `parse()` once per prefix its loop read (`registry.rs:277-336`:
    // `OptTable::check_all` gives the faults, `cut_error` calls `parse` with `options_cut`
    // on what the loop read before each fault and after the last) and prints only the
    // messages it has not printed yet. So every answer must carry the WHOLE chain.

    #[test]
    fn two_print_and_continue_errors_come_back_as_one_chain() {
        // `nl -b x -n y`: style (nl.c:501-503) then format (nl.c:553-556) — the loop
        // reads on past both and fails at nl.c:578-579, which is the single `Try` line.
        for (argv, want) in [
            (
                vec!["-b", "x", "-n", "y"],
                vec![
                    "invalid body numbering style: ‘x’",
                    "invalid line numbering format: ‘y’",
                ],
            ),
            (
                vec!["-h", "q", "-f", "q", "-n", "zz"],
                vec![
                    "invalid header numbering style: ‘q’",
                    "invalid footer numbering style: ‘q’",
                    "invalid line numbering format: ‘zz’",
                ],
            ),
        ] {
            let e = fail(&argv);
            assert_eq!(msgs(&e), want, "{argv:?}: in the order the loop met them");
            assert_eq!(
                e.code, None,
                "{argv:?}: the core's USAGE_EXIT (1) after the loop"
            );
            assert!(e.hint, "{argv:?}: nl.c:578-579 prints the Try line once");
            assert!(
                e.deferred,
                "{argv:?}: the last one is print-and-continue too"
            );
            assert!(
                !e.earlier.is_empty(),
                "{argv:?}: every earlier message is carried"
            );
            // asked as a cut (`options_cut`: what the loop read before a getopt error),
            // the same chain comes back whole — `nl.c` checks nothing after its loop that
            // this applet could answer, so the cut changes no message (04 §2)
            let c = fail_(&argv, true);
            assert_eq!(msgs(&c), want, "{argv:?}: the WHOLE chain on a cut as well");
            assert_eq!(
                (c.deferred, c.hint, c.code),
                (e.deferred, e.hint, e.code),
                "{argv:?}",
            );
        }
    }

    #[test]
    fn a_fatal_error_after_a_deferred_one_ends_the_chain() {
        // `nl -b x -w 0`: the style is printed and the loop reads on (nl.c:501-503),
        // then `xdectoimax` exits inside the loop (nl.c:542-544 → lib/xdectoint.c:70):
        // both lines, no `Try` line, exit 1, and nothing after it is read (the operand
        // `f` is never opened). The same shape with a `pBRE` (nl.c:268) after it.
        for (argv, want) in [
            (
                vec!["-b", "x", "-w", "0"],
                "invalid line number field width: ‘0’: Numerical result out of range",
            ),
            (vec!["-b", "x", "-bp["], "Invalid regular expression"),
            (
                vec!["-n", "zz", "-v", "x"],
                "invalid starting line number: ‘x’",
            ),
        ] {
            let e = fail(&argv);
            let all = msgs(&e);
            assert_eq!(all.len(), 2, "{argv:?}: the deferred one is kept in front");
            assert_eq!(all[1], want, "{argv:?}: the fatal one is last");
            assert_eq!(e.code, Some(1), "{argv:?}: the reference exits there");
            assert!(
                !e.hint && !e.deferred,
                "{argv:?}: no Try line, and the loop is over"
            );
        }
        // nothing after a fatal check is read, so its own value is the last message
        assert_eq!(
            msgs(&fail(&["-b", "x", "-w", "0", "-n", "y"])),
            vec![
                "invalid body numbering style: ‘x’",
                "invalid line number field width: ‘0’: Numerical result out of range",
            ],
            "the format error after the fatal one never happens",
        );
    }

    #[test]
    fn operands_and_the_end_of_options() {
        assert_eq!(
            a(&["a", "-", "--", "-b"]).files,
            vec![OsString::from("a"), "-".into(), "-b".into()]
        );
        assert!(a(&["--"]).files.is_empty());
        // an operand does not stop option processing (nl's optstring has no `+`)
        assert!(numbered(&a(&["f", "-ba"]).settings));
    }

    /// The replay, as strings, so the borrowed values can be compared in one scope.
    fn ev(argv: &[&str]) -> Vec<String> {
        let args: Vec<OsString> = argv.iter().map(OsString::from).collect();
        option_events(&args)
            .into_iter()
            .map(|e| match e {
                Event::Style(o, v) => format!("style {o:?} {}", show(v)),
                Event::Format(v) => format!("format {}", show(v)),
                Event::Number(o, v) => format!("number {o:?} {}", show(v)),
                Event::Text(o, v) => format!("text {o:?} {}", show(v)),
                Event::NoRenumber => "no-renumber".to_string(),
                Event::Display(true) => "help".to_string(),
                Event::Display(false) => "version".to_string(),
            })
            .collect()
    }

    fn show(v: &[u8]) -> String {
        String::from_utf8_lossy(v).into_owned() // lint: allow(lossy) test output only
    }

    #[test]
    fn the_option_replay_follows_glibc() {
        assert_eq!(ev(&["-ba"]), ["style Body a"]);
        assert_eq!(ev(&["-b", "a"]), ["style Body a"]);
        assert_eq!(ev(&["--body-numbering=a"]), ["style Body a"]);
        assert_eq!(ev(&["--body=a"]), ["style Body a"], "abbreviated");
        assert_eq!(
            ev(&["-bp", "-ba"]),
            ["style Body p", "style Body a"],
            "`-bp` is `-b` with the value `p`, and the last value wins"
        );
        assert_eq!(ev(&["-bpa"]), ["style Body pa"]);
        assert_eq!(ev(&["-p"]), ["no-renumber"]);
        assert_eq!(
            ev(&["-p", "-b"]),
            ["no-renumber"],
            "no value after `-b`: the core's error"
        );
        assert_eq!(ev(&["-sb"]), ["text Separator b"]);
        assert_eq!(ev(&["-h", r"p\(a\)"]), [r"style Header p\(a\)"]);
        assert_eq!(
            ev(&["x", "-ba"]),
            ["style Body a"],
            "permuted, as glibc does"
        );
        assert!(
            ev(&["--", "-ba"]).is_empty(),
            "after `--` everything is a file"
        );
        assert!(ev(&["-"]).is_empty(), "a lone `-` is stdin, not an option");
        assert!(ev(&["-x"]).is_empty(), "unknown option character");
        assert!(ev(&["--nope"]).is_empty(), "unknown long option");
        assert_eq!(ev(&["-ba", "--help"]), ["style Body a", "help"]);
        assert_eq!(ev(&["--version"]), ["version"]);
        assert_eq!(ev(&["-w", "-1"]), ["number Width -1"]);
        assert_eq!(ev(&["-d", "ab"]), ["text Delimiter ab"]);
        assert_eq!(ev(&["-n", "rz"]), ["format rz"]);
    }

    #[test]
    fn help_text_lists_every_in_scope_option() {
        let h = help_text();
        for o in [
            "-b",
            "--body-numbering",
            "-h",
            "--header-numbering",
            "-f",
            "--footer-numbering",
            "-d",
            "--section-delimiter",
            "-i",
            "--line-increment",
            "-l",
            "--join-blank-lines",
            "-n",
            "--number-format",
            "-p",
            "--no-renumber",
            "-s",
            "--number-separator",
            "-v",
            "--starting-line-number",
            "-w",
            "--number-width",
        ] {
            assert!(h.contains(o), "--help must list {o}");
        }
    }

    #[test]
    fn version_text_names_the_applet_and_version() {
        // the package version, so a release bump does not have to be repeated here
        assert!(
            version_text()
                .starts_with(String::from("nl (gvnix, GNU coreutils compatible) 9.4").as_str()),
            "{}",
            version_text(),
        );
    }

    // --- api-0.80: `OPTIONS_IN_ORDER` (04 §2, "Value errors before a later getopt error")

    use gvnix_applet_api::getopt::OptTable;

    /// What the core does for an applet with `OPTIONS_IN_ORDER` (`registry.rs:266-276,
    /// `cut_error`): the getopt model (`OptTable::check_at`) runs first; when it fails at
    /// argument *k*,
    /// `parse()` is called on the arguments before *k* with `options_cut = true`, and an
    /// error it returns there is the one the user sees. Without a getopt error `parse()`
    /// sees everything and `options_cut` is false.
    fn core_parse(argv: &[&str]) -> Result<NlArgs, UsageError> {
        let cmd = command();
        let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
        let (args, cut): (Vec<OsString>, bool) = match OptTable::new(&cmd).check_at(&raw) {
            Ok(_) => (raw, false),
            Err((at, _)) => (raw[..at].to_vec(), true),
        };
        let m = cmd
            .try_get_matches_from(std::iter::once(OsString::from("nl")).chain(args.iter().cloned()))
            .expect("clap takes the arguments before the option getopt failed on");
        let ctx = ParseCtx {
            prog: "nl".into(),
            args,
            options_cut: cut,
            ..Default::default()
        };
        parse(&m, &ctx)
    }

    #[test]
    fn an_in_loop_value_error_is_reported_before_a_later_getopt_error() {
        // Fatal *inside* the loop: the four numeric options (nl.c:541-544 `-w`,
        // 522-525 `-v`, 527-530 `-i`, 534-537 `-l` → lib/xdectoint.c:67-73
        // `error (EXIT_FAILURE, …)`) and a `pBRE` that does not compile
        // (nl.c:268 in `build_type_arg`, reached from nl.c:499, 507, 515). The
        // reference exits there, never reaching the option the core's getopt check
        // failed on: one line, exit 1, **no** `Try` line. So it is returned
        // `UsageError::fatal(msg, 1)`, not carried to `run()` as it is without a cut.
        for (argv, want) in [
            (
                vec!["-w", "x", "-s"],
                "invalid line number field width: ‘x’",
            ),
            (
                vec!["-w", "x", "-Q"],
                "invalid line number field width: ‘x’",
            ),
            (
                vec!["-w", "x", "--bogus"],
                "invalid line number field width: ‘x’",
            ),
            (
                vec!["--number-width=x", "-Q"],
                "invalid line number field width: ‘x’",
            ),
            (vec!["-v", "x", "-s"], "invalid starting line number: ‘x’"),
            (vec!["-i", "x", "-Q"], "invalid line number increment: ‘x’"),
            (
                vec!["-l", "0", "--bogus"],
                "invalid line number of blank lines: ‘0’: Numerical result out of range",
            ),
            (vec!["-bp[", "-Q"], "Invalid regular expression"),
            (vec!["-hp\\(", "-s"], "Unmatched ( or \\("),
        ] {
            let e = core_parse(&argv).unwrap_err();
            assert_eq!(e.message, want, "{argv:?}");
            assert_eq!(
                e.code,
                Some(1),
                "{argv:?}: the reference exits EXIT_FAILURE in the loop"
            );
            assert!(
                !e.hint,
                "{argv:?}: a value refused in the loop prints no Try line"
            );
        }
        // A style or format name the reference does not know is printed *in* the loop too
        // (nl.c:501, 509, 517, 553-556) but does not end the program: it sets `ok = false`,
        // the loop reads on, and only `if (!ok) usage (EXIT_FAILURE)` after it (nl.c:578-
        // 579) ends the run — which is exactly what prints the `Try` line. So the answer
        // keeps the `Try` line (04 §2: "no Try line unless GNU prints one"), comes first,
        // and is `deferred`: the core prints its own getopt error after it
        // (`GETOPT_CONTINUES`, api-0.81) — see the `nl-order-*` goldens, recorded from
        // GNU, and lib.rs's run-through-the-core test.
        for (argv, want) in [
            (vec!["-b", "x", "-s"], "invalid body numbering style: ‘x’"),
            (vec!["-h", "x", "-Q"], "invalid header numbering style: ‘x’"),
            (
                vec!["-f", "x", "--bogus"],
                "invalid footer numbering style: ‘x’",
            ),
            (
                vec!["--number-format=x", "-Q"],
                "invalid line numbering format: ‘x’",
            ),
            (vec!["-fx", "-Q"], "invalid footer numbering style: ‘x’"),
        ] {
            let e = core_parse(&argv).unwrap_err();
            assert_eq!(e.message, want, "{argv:?}");
            assert!(e.hint, "{argv:?}: the reference ends with a Try line here");
            assert!(
                e.deferred,
                "{argv:?}: the reference reads on; the core's line follows"
            );
        }
    }

    #[test]
    fn without_a_cut_parse_answers_the_fatal_value_errors_itself() {
        // Nothing is cut (no getopt error): a value `nl.c` refuses inside its loop and
        // exits on is `UsageError::fatal(msg, 1)` — the same `<prog>: <message>` line and
        // exit status the reference prints, no `Try` line. (Before api-0.81 this applet
        // carried the message to `run()` as an error record; the bytes and the status are
        // unchanged, only who prints them.)
        for (argv, want) in [
            (vec!["-w", "x"], "invalid line number field width: ‘x’"),
            (vec!["-bp["], "Invalid regular expression"),
            (vec!["f", "-i", "x"], "invalid line number increment: ‘x’"),
        ] {
            let e = core_parse(&argv).expect_err("{argv:?}: the applet answers it");
            assert_eq!(msgs(&e), vec![want], "{argv:?}");
            assert_eq!(e.code, Some(1), "{argv:?}: EXIT_FAILURE inside the loop");
            assert!(
                !e.hint && !e.deferred,
                "{argv:?}: no Try line, and the loop does not read on"
            );
        }
        // a style name is a deferred `UsageError`, with the Try line, cut or not
        let e = core_parse(&["-bq"]).unwrap_err();
        assert_eq!(e.message, "invalid body numbering style: ‘q’");
        assert!(e.hint, "nl.c:578-579 prints the Try line after the loop");
        assert!(e.deferred, "nl.c:501-503 prints and reads on");
    }

    #[test]
    fn a_cut_reports_nothing_after_the_option_the_getopt_error_names() {
        // `nl.c`'s loop *continues* after glibc's own error (default: `ok = false;`,
        // nl.c:572-574), so the reference prints a value error that sits after the
        // failing option too — but the cut gives the applet only the arguments *before*
        // it: it must answer `Ok` and let the core report the getopt error (04 §2, "
        // the getopt error wins"). Everything `nl.c` reports after its loop is the
        // `usage (EXIT_FAILURE)` at nl.c:578-579 — the core's own path prints that
        // once — and the operand list at nl.c:609-613 can report nothing (no FILE
        // names stdin), so there is no other post-loop check to skip.
        for argv in [
            vec!["-Q", "-w", "x"],
            vec!["-Q", "-n", "x"],
            vec!["--bogus", "-l", "0"],
        ] {
            assert!(
                core_parse(&argv).is_ok(),
                "{argv:?}: the value after the cut is not reported by this parse",
            );
            let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
            let (_, msg) = OptTable::new(&command()).check_at(&raw).err().unwrap();
            assert!(
                msg.starts_with("invalid option -- 'Q'") || msg == "unrecognized option '--bogus'",
                "{argv:?}: {msg}",
            );
        }
        // without a cut the same value *is* reported, by `parse` (see the test above):
        // the cut is what stops it, not any carry to `run()`
        assert_eq!(
            msgs(&core_parse(&["-w", "x"]).unwrap_err()),
            vec!["invalid line number field width: ‘x’"],
        );
    }
}
