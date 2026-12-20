use gvnix_applet_api::getopt::{LongMatch, OptTable, ValueKind};
use gvnix_applet_api::prelude::*;
use std::sync::{Arc, Mutex};

// In-scope flags (spec card §2), all of them:
//
//   -c, --bytes                  print the byte counts
//   -m, --chars                  print the character counts
//   -l, --lines                  print the newline counts
//   -w, --words                  print the word counts
//   -L, --max-line-length        print the length of the longest line
//   --files0-from=F              read NUL-separated input names from F (`-` = standard input)
//   --total=WHEN                 when to print a total line: auto | always | only | never
//   --debug                      (accepted; in this GNU version it changes nothing that
//                               the tool prints — see the note on `WcArgs::debug`)
//   FILE…                        the inputs
//
// upstream: src/uu/wc/src/wc.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`build_json`,
// the option part of `uumain`), adapted (08 §1.1 approach 3) in four places, each of which
// is what the reference does and upstream does not:
//
//   * `-L`'s long option is `--max-line-length`, as `wc.c` spells it; upstream calls it
//     `--max-extended-line`, which GNU answers with `unrecognized option`.
//   * the options are declared in `wc.c`'s order — its `longopts` table, which is also the
//     order of its `--help` text — so an ambiguous abbreviation would be listed as glibc
//     lists it;
//   * no `trailing_var_arg`, no `allow_hyphen_values`: GNU's `optstring` has no `+`, so
//     `getopt_long` permutes. `wc f -l` reads `f` for newlines and `wc - -l` reads the
//     standard input, while `wc -n f` is an unknown option. Upstream stops option parsing at
//     the first operand, which gives all three differently;
//   * no `--debug` and no `-h`/`-V`: those are not in `wc.c`'s `optstring`/`longopts`
//     (`--debug` is a uutils extension, and the spec card §2 does not list it).
//
// The arguments are read through the core's `getopt_long` model (`OptTable`), the way
// `seq` does it: glibc's wording for an unknown, ambiguous or valueless option comes from
// there, and the values and operands come from `scan`, so the two cannot disagree about
// which token was which. `--total`'s value is then checked as `argmatch` does, because
// glibc's message for a refused value lists every candidate.

mod options {
    pub const BYTES: &str = "bytes";
    pub const CHARS: &str = "chars";
    pub const LINES: &str = "lines";
    pub const WORDS: &str = "words";
    pub const MAX_LINE_LENGTH: &str = "max-line-length";
    pub const TOTAL: &str = "total";
    pub const DEBUG: &str = "debug";
    pub const FILES0_FROM: &str = "files0-from";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
    pub const FILE: &str = "file";
}

/// Which counts this run computes and when it writes a total row: the reference's own types,
/// kept in `upstream::wc` next to the column-width rule that uses them.
pub use crate::upstream::wc::{Show, TotalWhen};

/// What the arguments ask for.
#[derive(Clone, Debug)]
pub struct WcArgs {
    pub show: Show,
    pub total: TotalWhen,
    /// `--files0-from=F`: the file holding the names, or `-` for the stage input.
    pub files0_from: Option<OsString>,
    pub operands: Vec<OsString>,
    pub display: Option<Display>,
    /// `--debug`: one of `wc.c`'s long options, absent from its `--help`. In the pinned
    /// reference it changes nothing that is printed or counted (measured: files, pipes,
    /// large files, every count) — the switch selects an implementation the tool does not
    /// report on. It is accepted, and recorded, so that the option itself is not an error.
    pub debug: bool,
    /// The column width of this run: `run` works it out from the sizes of the inputs before
    /// reading any of them, as GNU does, and leaves it here for the text formatter to read
    /// when it renders a row. It is on the invocation because `text_formatter` is given the
    /// invocation and nothing else (04 §9); `CONTRACT_REQUEST.md` asks for a better way.
    pub text: TextWidth,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

#[derive(Clone, Debug, Default)]
pub struct TextWidth(Arc<Mutex<Option<usize>>>);

impl TextWidth {
    pub fn set(&self, width: usize) {
        *self.0.lock().unwrap_or_else(|p| p.into_inner()) = Some(width);
    }

    /// What to use before `run` has decided — nothing padded. A width of 1 is also what the
    /// reference uses for a single count of a single input.
    pub fn width(&self) -> usize {
        self.0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .unwrap_or(1)
    }
}

/// GNU's option table, in `wc.c`'s `longopts` order: bytes, chars, lines, files0-from,
/// max-line-length, words, total, help, version.
pub fn command() -> clap::Command {
    Command::new("wc")
        .disable_help_flag(true)
        .disable_version_flag(true)
        // Repeating an option is legal: GNU's loop simply sets the flag again, and the last
        // value of `--total`/`--files0-from` is the one that counts. clap needs the same
        // permission (`cat` declares it the same way); without it clap refuses the second
        // occurrence with its own message, which is not the reference's.
        .args_override_self(true)
        .infer_long_args(true)
        .arg(
            Arg::new(options::BYTES)
                .short('c')
                .long(options::BYTES)
                .help("print the byte counts")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(options::CHARS)
                .short('m')
                .long(options::CHARS)
                .help("print the character counts")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(options::LINES)
                .short('l')
                .long(options::LINES)
                .help("print the newline counts")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(options::FILES0_FROM)
                .long(options::FILES0_FROM)
                .help("read input from the files specified by NUL-terminated names in file F; If F is - then read names from standard input")
                .value_name("F")
                // glibc takes the next word as the value whatever it looks like (`wc
                // --files0-from --help` reads the file named `--help`), so clap must not
                // treat a hyphen-leading value as an option. Repeating the option is legal
                // (the last value wins, as `getopt_long` reads them one by one), and
                // `Append` is what lets clap get that far: the values are read from `scan`.
                .allow_hyphen_values(true)
                .action(ArgAction::Append)
                // a list file's name is bytes, not text (`wc --files0-from=$'\xff'`)
                .value_parser(value_parser!(OsString)),
        )
        .arg(
            Arg::new(options::MAX_LINE_LENGTH)
                .short('L')
                .long(options::MAX_LINE_LENGTH)
                .help("print the maximum display width")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(options::WORDS)
                .short('w')
                .long(options::WORDS)
                .help("print the word counts")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(options::DEBUG)
                .long(options::DEBUG)
                .help("print debugging information about the implementation (accepted; the reference prints none)")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(options::TOTAL)
                .long(options::TOTAL)
                .help("when to print a line with total counts; WHEN can be: auto, always, only, never")
                .value_name("WHEN")
                // as above: `wc --total -l` refuses the value `-l`, as glibc's argmatch does
                .allow_hyphen_values(true)
                .action(ArgAction::Append),
        )
        .arg(
            Arg::new(options::HELP)
                .long(options::HELP)
                .help("display this help and exit")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(options::VERSION)
                .long(options::VERSION)
                .help("output version information and exit")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(options::FILE)
                .action(ArgAction::Append)
                .value_name("FILE")
                // names are bytes: `wc` counts a file whose name is not valid UTF-8 and
                // prints it quoted, exactly as the reference does
                .value_parser(value_parser!(OsString)),
        )
}

/// The same options as `command()`, with the two values declared the way `wc.c` declares
/// them (`required_argument`, not optional). The core's `OptTable` reads its rules — is this
/// the option's value, does it end the loop — from the declaration, and glibc's answers come
/// from there; clap needs the lenient form so that a missing value reaches `parse()` to be
/// reported in glibc's wording rather than clap's. (As in `seq`'s `strict_command`.)
fn table_command() -> Command {
    let c = command();
    c.mut_arg(options::TOTAL, |a| a.num_args(1))
        .mut_arg(options::FILES0_FROM, |a| a.num_args(1))
}

pub fn parse(m: &ArgMatches, c: &ParseCtx) -> Result<WcArgs, UsageError> {
    let _ = m;
    let table = OptTable::new(&table_command());
    // The option loop, in the order the arguments are written: `scan` walks it the way
    // `wc.c`'s `getopt_long` loop does, and stops where that loop would stop — on
    // `--help`/`--version`, or on a `--total` value `argmatch` refuses. Anything the loop
    // would refuse before that point (an unknown, ambiguous or valueless option) is the
    // core's getopt model's answer, asked about the same prefix of the arguments.
    let got = scan(&c.args, &table);
    let upto = got.stopped_at.unwrap_or(c.args.len());
    table.check(&c.args[..upto]).map_err(UsageError::new)?;
    match got.stop {
        Some(Stop::Help) => return Ok(display_only(Display::Help)),
        Some(Stop::Version) => return Ok(display_only(Display::Version)),
        Some(Stop::TotalBad { value }) => {
            return Err(UsageError::new(argmatch(&value).unwrap_err()));
        }
        None => {}
    }
    let total = match got.total.as_deref() {
        None => TotalWhen::default(),
        Some(v) => argmatch(v).map_err(UsageError::new)?,
    };
    // `wc.c`: `extra operand %s`, with `quotef` — the first operand only, and quoted even
    // when it would not need it (measured: a plain `f1.txt` comes back as `'f1.txt'`).
    if let (Some(_f), Some(first)) = (&got.files0, got.operands.first()) {
        return Err(UsageError::new(format!(
            "extra operand {}\nfile operands cannot be combined with --files0-from",
            quote_name(first, QuoteStyle::ShellEscapeAlways)
        )));
    }

    Ok(WcArgs {
        show: got.show.or_default(),
        total,
        files0_from: got.files0,
        operands: got.operands,
        display: None,
        debug: got.debug,
        text: TextWidth::default(),
    })
}

fn display_only(d: Display) -> WcArgs {
    WcArgs {
        show: Show::default().or_default(),
        total: TotalWhen::default(),
        files0_from: None,
        operands: vec![],
        display: Some(d),
        debug: false,
        text: TextWidth::default(),
    }
}

/// What the option loop found.
#[derive(Debug, Default)]
struct Scan {
    show: Show,
    debug: bool,
    total: Option<OsString>,
    files0: Option<OsString>,
    operands: Vec<OsString>,
    stop: Option<Stop>,
    stopped_at: Option<usize>,
}

#[derive(Debug)]
enum Stop {
    Help,
    Version,
    /// A `--total` value `argmatch` refuses: the loop is over, and the value is what to
    /// report.
    TotalBad {
        value: OsString,
    },
}

/// The arguments as `wc.c`'s `getopt_long` loop reads them: flags by name or abbreviation,
/// the two values (inline or in the next argument), and every other token as an operand —
/// in the order they were typed, which is the order the inputs are read.
///
/// The table decides what is an option; a lone `-` is not one (glibc), and after `--`
/// nothing is. `stopped_at` is the index after the token that ended the loop, or `None` if
/// it ran to the end of the arguments.
fn scan(argv: &[OsString], table: &OptTable) -> Scan {
    let mut s = Scan::default();
    let mut i = 0;
    let mut operands_only = false;
    while i < argv.len() {
        let a = argv[i].clone();
        i += 1;
        if operands_only {
            s.operands.push(a);
            continue;
        }
        let b = a.as_encoded_bytes();
        if b == b"--" {
            operands_only = true;
            continue;
        }
        if let Some(long) = b.strip_prefix(b"--") {
            let (name, inline) = match long.iter().position(|c| *c == b'=') {
                Some(k) => (
                    &long[..k],
                    Some(crate::platform::os_from_bytes(&long[k + 1..])),
                ),
                None => (long, None),
            };
            let LongMatch::Found(full, kind) = table.lookup_long(&String::from_utf8_lossy(name))
            else {
                continue; // an unknown or ambiguous option: `check` answers it
            };
            let value = |i: &mut usize| -> Option<OsString> {
                match (&inline, kind) {
                    (Some(v), _) => Some(v.clone()),
                    (None, ValueKind::Required) if *i < argv.len() => {
                        let v = argv[*i].clone();
                        *i += 1;
                        Some(v)
                    }
                    // glibc would refuse this one; `check` says so, in its wording.
                    _ => None,
                }
            };
            match full.as_str() {
                options::BYTES => s.show.bytes = true,
                options::CHARS => s.show.chars = true,
                options::LINES => s.show.lines = true,
                options::WORDS => s.show.words = true,
                options::MAX_LINE_LENGTH => s.show.max_line_length = true,
                options::DEBUG => s.debug = true,
                options::TOTAL => {
                    s.total = value(&mut i);
                    if let Some(v) = s.total.as_deref().filter(|v| argmatch(v).is_err()) {
                        s.stop = Some(Stop::TotalBad {
                            value: v.to_owned(),
                        });
                        s.stopped_at = Some(i);
                        return s;
                    }
                }
                options::FILES0_FROM => s.files0 = value(&mut i),
                options::HELP => {
                    s.stop = Some(Stop::Help);
                    s.stopped_at = Some(i);
                    return s;
                }
                options::VERSION => {
                    s.stop = Some(Stop::Version);
                    s.stopped_at = Some(i);
                    return s;
                }
                _ => {}
            }
            continue;
        }
        let Some(cluster) = b.strip_prefix(b"-").filter(|c| !c.is_empty()) else {
            s.operands.push(a);
            continue;
        };
        for c in String::from_utf8_lossy(cluster).chars() {
            match table.short(c) {
                Some(ValueKind::None) => match c {
                    'c' => s.show.bytes = true,
                    'm' => s.show.chars = true,
                    'l' => s.show.lines = true,
                    'w' => s.show.words = true,
                    'L' => s.show.max_line_length = true,
                    _ => {}
                },
                // glibc takes a short option's value inline or as the next word; `wc.c` has
                // no such option, so `check` has refused whatever reached here.
                _ => break,
            }
        }
    }
    s
}

/// glibc's `argmatch` over `wc.c`'s four `totaltype` names: an exact name, or a prefix that
/// matches exactly one; otherwise the refusal, which names every candidate in the order
/// `argmatch.c`'s table lists them (`auto, always, only, never`) — the message the reference
/// writes, without the `Try` line the core adds to a usage error.
fn argmatch(value: &OsStr) -> Result<TotalWhen, String> {
    const NAMES: [&str; 4] = ["auto", "always", "only", "never"];
    const VALUES: [TotalWhen; 4] = [
        TotalWhen::Auto,
        TotalWhen::Always,
        TotalWhen::Only,
        TotalWhen::Never,
    ];
    let b = value.as_encoded_bytes();
    let exact = NAMES.iter().position(|n| n.as_bytes() == b);
    let hits: Vec<usize> = (0..NAMES.len())
        .filter(|i| NAMES[*i].as_bytes().starts_with(b))
        .collect();
    let chosen = match exact {
        Some(i) => Some(i),
        None if hits.len() == 1 => Some(hits[0]),
        _ => None,
    };
    match chosen {
        Some(i) => Ok(VALUES[i]),
        None => {
            // A prefix of several names is "ambiguous", a name that matches none is
            // "invalid" — and an empty value is a prefix of all four, which the reference
            // calls ambiguous. The candidates are listed in the table's order.
            let kind = if hits.is_empty() {
                "invalid"
            } else {
                "ambiguous"
            };
            // glibc quotes the option name too, in the locale's quote style (`‘--total’`).
            let mut msg = format!(
                "{kind} argument {} for {}",
                quote_arg(&String::from_utf8_lossy(b)),
                quote_arg(&format!("--{}", options::TOTAL))
            );
            msg.push_str("\nValid arguments are:");
            for n in NAMES {
                msg.push_str(&format!("\n  - {}", quote_arg(n)));
            }
            Err(msg)
        }
    }
}

/// GNU's `--help`/`--version` text. The usage and option paragraphs are the reference's
/// (recorded with `cargo xtask gnu-run wc`); the closing block is gvnix's, as in every
/// applet here — GNU's names its own authors and bug address.
pub fn help_text() -> String {
    let mut s = String::from(
        r#"Usage: wc [OPTION]... [FILE]...
  or:  wc [OPTION]... --files0-from=F
Print newline, word, and byte counts for each FILE, and a total line if
more than one FILE is specified.  A word is a non-zero-length sequence of
printable characters delimited by white space.

With no FILE, or when FILE is -, read standard input.

The options below may be used to select which counts are printed, always in
the following order: newline, word, character, byte, maximum line length.
  -c, --bytes            print the byte counts
  -m, --chars            print the character counts
  -l, --lines            print the newline counts
      --files0-from=F    read input from the files specified by
                           NUL-terminated names in file F;
                           If F is - then read names from standard input
  -L, --max-line-length  print the maximum display width
  -w, --words            print the word counts
      --total=WHEN       when to print a line with total counts;
                           WHEN can be: auto, always, only, never
      --help        display this help and exit
      --version     output version information and exit
"#,
    );
    s.push_str(HELP_TAIL);
    s
}

const HELP_TAIL: &str = "\nGNU coreutils online help: <https://www.gnu.org/software/coreutils/>\nReport any translation bugs to <https://translationproject.org/team/>\nFull documentation <https://www.gnu.org/software/coreutils/wc>\nor available locally via: info '(coreutils) wc invocation'\n";

/// gvnix's version text, in the shape every applet here uses.
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Wc as gvnix_applet_api::AppletImpl>::META)
}

#[cfg(test)]
pub(crate) fn matches_for(argv: &[&str]) -> ArgMatches {
    command()
        .try_get_matches_from(std::iter::once("wc".into()).chain(argv.iter().map(OsString::from)))
        .unwrap_or_else(|e| panic!("clap must accept {argv:?}: {e}"))
}

#[cfg(test)]
pub(crate) fn ctx_for(argv: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "wc".into(),
        args: argv.iter().map(OsString::from).collect(),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(argv: &[&str]) -> WcArgs {
        parse(&matches_for(argv), &ctx_for(argv)).expect("parse")
    }

    /// The message the reference writes, without the `<prog>: ` prefix and the `Try` line
    /// that the core adds to every usage error.
    fn refused(argv: &[&str]) -> String {
        match parse(&matches_for(argv), &ctx_for(argv)) {
            Err(e) => e.message,
            Ok(a) => panic!("{argv:?} should be refused, got {a:?}"),
        }
    }

    #[test]
    fn no_flags_means_the_default_count_set() {
        let a = p(&[]);
        assert_eq!(
            a.show,
            Show {
                lines: true,
                words: true,
                bytes: true,
                ..Default::default()
            }
        );
        assert_eq!(a.total, TotalWhen::Auto);
        assert!(a.files0_from.is_none());
        assert!(a.operands.is_empty());
        assert_eq!(a.text.width(), 1);
    }

    /// `--debug` is one of `wc.c`'s long options (not in its help); §3 puts every GNU
    /// option of this command in scope, so it is accepted and changes nothing else.
    #[test]
    fn debug_is_accepted_and_changes_nothing() {
        for argv in [&["--debug"][..], &["--de"][..], &["--d", "-l"][..]] {
            let a = p(argv);
            assert!(a.debug, "{argv:?}");
            assert_eq!(a.operands, p(&argv[argv.len() - 1..]).operands, "{argv:?}");
        }
        assert!(!p(&["-l"]).debug);
    }

    #[test]
    fn count_flags_add_up_in_any_order() {
        for argv in [
            &["-l", "-c"][..],
            &["-lc"][..],
            &["-c", "-l"][..],
            &["--bytes", "--lines"][..],
            &["--byte", "--line"][..],
        ] {
            let a = p(argv);
            assert!(a.show.lines && a.show.bytes, "{argv:?}");
            assert!(
                !a.show.words && !a.show.chars && !a.show.max_line_length,
                "{argv:?}"
            );
        }
        assert_eq!(
            p(&["-w", "-L"]).show,
            Show {
                words: true,
                max_line_length: true,
                ..Default::default()
            }
        );
        assert_eq!(p(&["-L"]).show.number_enabled(), 1);
        assert_eq!(p(&[]).show.number_enabled(), 3);
        assert_eq!(p(&["-lmwcL"]).show.number_enabled(), 5);
    }

    /// GNU's `optstring` has no `+`, so `getopt_long` permutes: an option after an operand
    /// is still an option, and a lone `-` is an operand naming the standard input.
    #[test]
    fn options_and_operands_mix_as_getopts_does() {
        let a = p(&["f1", "-l"]);
        assert!(a.show.lines && !a.show.words, "{a:?}");
        assert_eq!(a.operands, vec![OsString::from("f1")]);

        let a = p(&["-", "-l"]);
        assert!(a.show.lines, "{a:?}");
        assert_eq!(a.operands, vec![OsString::from("-")]);

        let a = p(&["b", "-c", "a"]);
        assert_eq!(
            a.operands,
            vec![OsString::from("b"), OsString::from("a")],
            "{a:?}"
        );

        // `--` ends the options: what follows is an operand, `-` included.
        let a = p(&["--", "-"]);
        assert_eq!(a.operands, vec![OsString::from("-")]);
        assert_eq!(a.show, p(&[]).show);
        let a = p(&["--", "--total"]);
        assert_eq!(a.operands, vec![OsString::from("--total")]);
        // An option that is not GNU's, wherever it appears: the core's option front end
        // answers those in glibc's wording (04 §2), which `the_option_front_end_refuses`
        // below checks through the whole run.
        // (the front end refuses `-x`/`--nope` before `parse` runs, in glibc's wording;
        // `help_and_version_are_recognized` checks that through the whole run)
    }

    #[test]
    fn files0_from_takes_its_value_inline_or_as_the_next_word() {
        for (argv, want) in [
            (vec!["--files0-from=list"], OsString::from("list")),
            (vec!["--files0-from="], OsString::new()),
            (vec!["--files0-from=-"], OsString::from("-")),
            (vec!["--files0-from", "list"], OsString::from("list")),
            (vec!["--files", "list"], OsString::from("list")),
        ] {
            let a = p(&argv);
            assert_eq!(a.files0_from, Some(want), "{argv:?}");
            assert!(a.operands.is_empty(), "{argv:?}");
        }
        // glibc takes the next word even when it looks like an option.
        assert_eq!(
            p(&["--files0-from", "--help"]).files0_from,
            Some(OsString::from("--help"))
        );
        // A value-taking option with no value never reaches `parse`: the core's getopt
        // model refuses it first, in glibc's wording (`the_option_front_end_uses_glibc`).
    }

    /// `wc.c`: `extra operand <first operand, quoted>`, then the explanation.
    #[test]
    fn operands_with_files0_from_are_refused_in_gnus_wording() {
        for (argv, want) in [
            (vec!["--files0-from=l", "a"], "extra operand 'a'"),
            (vec!["--files0-from=l", "a", "b"], "extra operand 'a'"),
            (vec!["--files0-from=l", "a b", "c"], "extra operand 'a b'"),
            (vec!["--files0-from=l", "simple"], "extra operand 'simple'"),
        ] {
            let m = refused(&argv);
            assert_eq!(
                m,
                format!("{want}\nfile operands cannot be combined with --files0-from"),
                "{argv:?}"
            );
        }
    }

    /// `argmatch`: an exact name, or an unambiguous prefix of one.
    #[test]
    fn total_values_are_argmatchs() {
        for (v, want) in [
            ("auto", TotalWhen::Auto),
            ("always", TotalWhen::Always),
            ("only", TotalWhen::Only),
            ("never", TotalWhen::Never),
            ("aut", TotalWhen::Auto),
            ("alwa", TotalWhen::Always),
            ("on", TotalWhen::Only),
            ("nev", TotalWhen::Never),
        ] {
            assert_eq!(argmatch(OsStr::new(v)).unwrap(), want, "{v}");
        }
        assert_eq!(p(&["--total=always"]).total, TotalWhen::Always);
        assert_eq!(p(&["--total", "only"]).total, TotalWhen::Only);
        assert_eq!(p(&["--to=never"]).total, TotalWhen::Never);
    }

    /// The two refusals, in glibc's wording: an unknown value, and a prefix of two names.
    #[test]
    fn a_refused_total_value_lists_every_candidate() {
        let valid = "Valid arguments are:\n  - \u{2018}auto\u{2019}\n  - \u{2018}always\u{2019}\n  - \u{2018}only\u{2019}\n  - \u{2018}never\u{2019}";
        assert_eq!(
            refused(&["--total=x"]),
            format!("invalid argument \u{2018}x\u{2019} for \u{2018}--total\u{2019}\n{valid}")
        );
        assert_eq!(
            refused(&["--total=a"]),
            format!("ambiguous argument \u{2018}a\u{2019} for \u{2018}--total\u{2019}\n{valid}")
        );
        assert_eq!(
            refused(&["--total="]),
            format!("ambiguous argument \u{2018}\u{2019} for \u{2018}--total\u{2019}\n{valid}")
        );
        assert_eq!(
            refused(&["--total", "-l"]),
            format!("invalid argument \u{2018}-l\u{2019} for \u{2018}--total\u{2019}\n{valid}")
        );
        assert_eq!(
            refused(&["--files0-from", "l", "a"])
                .lines()
                .next()
                .unwrap(),
            "extra operand 'a'"
        );
    }

    /// `wc.c` answers `--help`/`--version` while it parses, so a later bad option never
    /// reaches the error, and an earlier one wins over the help.
    #[test]
    fn the_option_loop_answers_in_order() {
        assert_eq!(p(&["--help", "--total=x"]).display, Some(Display::Help));
        assert_eq!(p(&["--he"]).display, Some(Display::Help));
        assert_eq!(p(&["--ver"]).display, Some(Display::Version));
        assert!(
            refused(&["--total=x", "--help"])
                .starts_with("invalid argument \u{2018}x\u{2019} for \u{2018}--total\u{2019}")
        );
        assert_eq!(p(&["--total=only", "--help"]).display, Some(Display::Help));
        assert_eq!(p(&["f1", "--help"]).display, Some(Display::Help));
        // after `--`, `--help` is a file name
        assert_eq!(
            p(&["--", "--help"]).operands,
            vec![OsString::from("--help")]
        );
        assert_eq!(p(&["--", "-V"]).operands, vec![OsString::from("-V")]);
    }

    /// The core's option front end answers unknown options and valueless ones in glibc's
    /// wording, before `parse` is called (04 §2).
    #[test]
    fn the_option_front_end_uses_glibc_wording() {
        for (argv, want) in [
            (
                vec!["--total"],
                "wc: option '--total' requires an argument\n",
            ),
            (
                vec!["--files0-from"],
                "wc: option '--files0-from' requires an argument\n",
            ),
            (vec!["-x"], "wc: invalid option -- 'x'\n"),
            (vec!["--max-line-length=y"], "wc: "),
        ] {
            let out = gvnix_applet_api::testing::run::<crate::Wc>(&argv, b"a\n");
            let err = String::from_utf8_lossy(&out.stderr).into_owned();
            assert_eq!(out.code, 1, "{argv:?}: {err}");
            assert!(err.starts_with(want), "{argv:?}: {err}");
        }
    }

    #[test]
    fn help_and_version_are_recognized() {
        assert_eq!(p(&["--help"]).display, Some(Display::Help));
        assert_eq!(p(&["--version"]).display, Some(Display::Version));
        // `-h`/`-V` are not in GNU's optstring, and `--debug` is not in its `longopts`;
        // the argument front end refuses them, which the whole run shows.
        for argv in [&["-h"][..], &["-V"][..], &["--nope"][..]] {
            let out = gvnix_applet_api::testing::run::<crate::Wc>(argv, b"");
            assert_eq!(out.code, 1, "{argv:?} must be refused");
            assert!(out.stdout.is_empty(), "{argv:?} printed something: {out:?}");
            let err = String::from_utf8_lossy(&out.stderr).into_owned();
            assert!(
                err.starts_with("wc: ") && err.contains("Try 'wc --help'"),
                "{argv:?}: {err}"
            );
        }
        let e = String::from_utf8_lossy(
            &gvnix_applet_api::testing::run::<crate::Wc>(&["-h"], b"").stderr,
        )
        .into_owned();
        assert_eq!(
            e, "wc: invalid option -- 'h'\nTry 'wc --help' for more information.\n",
            "the option table must not know -h"
        );
        let e = String::from_utf8_lossy(
            &gvnix_applet_api::testing::run::<crate::Wc>(&["--nope"], b"").stderr,
        )
        .into_owned();
        assert_eq!(
            e,
            "wc: unrecognized option '--nope'\nTry 'wc --help' for more information.\n"
        );
        // `--debug`, which its help does not mention, is accepted (see `debug_is_accepted`).
        let out = gvnix_applet_api::testing::run::<crate::Wc>(&["--debug", "-l"], b"a\n");
        assert_eq!(out.code, 0);
        assert_eq!(out.stdout, b"1\n");
        assert_eq!(out.stderr, b"");
    }

    #[test]
    fn the_help_text_is_the_references() {
        let h = help_text();
        assert!(h.starts_with(
            "Usage: wc [OPTION]... [FILE]...\n  or:  wc [OPTION]... --files0-from=F\n"
        ));
        for f in [
            "  -c, --bytes            print the byte counts",
            "  -m, --chars            print the character counts",
            "  -l, --lines            print the newline counts",
            "      --files0-from=F    read input from the files specified by",
            "  -L, --max-line-length  print the maximum display width",
            "  -w, --words            print the word counts",
            "      --total=WHEN       when to print a line with total counts;",
            "      --help        display this help and exit",
            "      --version     output version information and exit",
            "or available locally via: info '(coreutils) wc invocation'",
        ] {
            assert!(h.contains(f), "help is missing {f:?}");
        }
        assert!(h.ends_with('\n'));
    }

    #[test]
    fn version_is_gvnixs_own() {
        let v = version_text();
        assert!(v.starts_with(&String::from("wc (gvnix, GNU coreutils compatible) 9.4")));
        assert!(v.contains("Written for gvnix, from uutils/coreutils."));
    }

    #[test]
    fn total_visibility_is_the_references_table() {
        assert_eq!(p(&[]).total, TotalWhen::Auto);
        assert_eq!(p(&["--total=always"]).total, TotalWhen::Always);
        assert_eq!(p(&["--total=only"]).total, TotalWhen::Only);
        assert_eq!(p(&["--total=never"]).total, TotalWhen::Never);
        let auto = TotalWhen::Auto;
        assert!(!auto.is_row_visible(0) && !auto.is_row_visible(1) && auto.is_row_visible(2));
        for t in [TotalWhen::Always, TotalWhen::Only] {
            assert!(t.is_row_visible(1));
        }
        assert!(!TotalWhen::Never.is_row_visible(9));
        assert!(!TotalWhen::Only.shows_inputs());
        assert!(TotalWhen::Auto.shows_inputs());
    }

    /// The width is the run's, not the arguments': `run` sets it once and the clone the
    /// formatter was built from reads it.
    #[test]
    fn the_width_cell_is_shared_with_the_formatters_copy() {
        let a = p(&["-l"]);
        let b = a.clone();
        a.text.set(7);
        assert_eq!(b.text.width(), 7);
    }
}
