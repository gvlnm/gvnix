//! Argument parsing: `command()` for the core's option checks, the help and version text,
//! and `parse()` for the typed view.
//!
//! The option loop is replayed by [`scan`], in the order the reference's `getopt_long`
//! reaches the arguments (`truncate.c:265`, optstring `"cors:"` — note the *absence* of a
//! leading `+`, which is why `truncate -s 5 a -s 10 b` gives both files size 10: options
//! written after an operand are still read, and the last `-s` applies to every file). What
//! the reference checks *while* it reads the options — reading `-s SIZE`, which is where
//! `Invalid number`, `multiple relative modifiers specified` and `division by zero` come
//! from — is checked here, at that point; that is what
//! [`OPTIONS_IN_ORDER`](super::Truncate) tells the core to expect (04 §2). What it checks
//! after the loop is in [`parse`], in GNU's order.

use gvnix_applet_api::getopt::{LongMatch, OptTable, ValueKind};
use gvnix_applet_api::prelude::*;

use crate::upstream::{Mode, parse_size_arg};

/// Option ids, as `command()` declares them (the core's `--gvnix` splitter reads them from
/// there, 04 §8) and as [`Scan::apply`] matches them.
pub mod options {
    pub const NO_CREATE: &str = "no-create";
    pub const IO_BLOCKS: &str = "io-blocks";
    pub const REFERENCE: &str = "reference";
    pub const SIZE: &str = "size";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
    pub const FILES: &str = "files";
}

/// A `-s SIZE` argument as the reference keeps it: the mode, and the magnitude — in bytes,
/// or in I/O blocks with `-o`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub mode: Mode,
    pub value: u64,
}

/// What the run prints instead of truncating anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// The typed arguments.
#[derive(Clone, Debug, Default)]
pub struct TruncateArgs {
    /// The `FILE...` operands, in argument order (`optind..argc` of `truncate.c`).
    pub operands: Vec<OsString>,
    /// `-c`, `--no-create`.
    pub no_create: bool,
    /// `-o`, `--io-blocks`.
    pub io_blocks: bool,
    /// `-r RFILE`, `--reference=RFILE`. The last one read wins (measured:
    /// `truncate -r a -r b -s +1 c` sizes `c` from `b`).
    pub reference: Option<OsString>,
    /// `-s SIZE`, `--size=SIZE`. The last one read wins, mode included (measured on a
    /// 5-byte file: `-s 3 -s +5` gives 10, `-s +5 -s 3` gives 8).
    pub size: Option<Size>,
    /// `-h`/`--help` or `--version`: print and exit 0 (see [`Display`]).
    pub display: Option<Display>,
    /// A size GNU refuses (`Invalid number`, `division by zero`): reported by `run` as one
    /// error record — exit 1, and no `Try 'truncate --help'` line, which the core adds to a
    /// [`UsageError`]. `None` is the normal case. With `ctx.options_cut` (api-0.80, 04 §2)
    /// the same message comes back from [`parse`] instead.
    pub error: Option<String>,
}

impl TruncateArgs {
    /// One line saying what this run does, for `gvnix plan truncate …`.
    pub fn describe(&self, _: &PlanCtx) -> String {
        let mut parts: Vec<String> = Vec::new();
        if self.no_create {
            parts.push("-c".into());
        }
        if self.io_blocks {
            parts.push("-o".into());
        }
        if let Some(r) = &self.reference {
            parts.push(format!("-r {}", r.to_string_lossy())); // lint: allow(lossy) plan text only
        }
        if let Some(z) = &self.size {
            let unit = if self.io_blocks { "blocks" } else { "bytes" };
            parts.push(format!("-s {}{} {unit}", z.mode.prefix(), z.value));
        }
        if let Some(d) = self.display {
            parts.push(match d {
                Display::Help => "--help".into(),
                Display::Version => "--version".into(),
            });
        }
        if let Some(e) = &self.error {
            parts.push(format!("refused({e})"));
        }
        if parts.is_empty() {
            parts.push("(nothing)".into());
        }
        format!(
            "truncate {} of {} file(s)",
            parts.join(" "),
            self.operands.len()
        )
    }
}

/// upstream: `uu_app()` of `src/uu/truncate/src/truncate.rs`, with GNU 9.4's `long_options`
/// order (`truncate.c:257-262`) and help wording. Three adaptations, all measured against
/// the reference container:
///
/// * `-r`/`-s` take values that start with `-`, because glibc hands the next word to an
///   option that wants one whatever it looks like (`truncate -s -4 f` shrinks `f` by 4,
///   `truncate -s -o f` answers `Invalid number: ‘-o’`, `truncate -r -4 -s +1 f` answers
///   `cannot stat '-4'`). This does not make the option table lenient: that flag follows
///   hyphen-taking *operands*, and truncate's operands are ordinary (`-4` alone is
///   `invalid option -- '4'`).
/// * `--help`/`--version` are long-only: `-h` and `-?` are `invalid option` in the
///   reference. They are plain `SetTrue` flags so that the applet prints its own text
///   (clap's layout is not GNU's), and the core still sees them as ends of the option loop
///   (`OptTable` reads the `help`/`version` ids, and `truncate --help -s %0` prints the
///   help while `truncate -s %0 --help` prints the error).
/// * the operand takes no `-` prefix, so `truncate -s 5 -` is a file called `-` (measured).
pub fn command() -> Command {
    use options::*;
    Command::new("truncate")
        .infer_long_args(true)
        .about("Shrink or extend the size of each FILE to the specified size")
        .override_usage("truncate OPTION... FILE...")
        // GNU's order: usage line, summary, options, then the notes.
        .help_template("{usage-heading} {usage}\n\n{about-with-newline}{options}\n{after-help}")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .arg(
            Arg::new(NO_CREATE)
                .short('c')
                .long(NO_CREATE)
                .action(ArgAction::SetTrue)
                .help("do not create any files"),
        )
        .arg(
            Arg::new(IO_BLOCKS)
                .short('o')
                .long(IO_BLOCKS)
                .action(ArgAction::SetTrue)
                .help("treat SIZE as number of IO blocks instead of bytes"),
        )
        .arg(
            // `Append`, not `Set`: glibc lets `-r` and `-s` be given more than once and the
            // last value wins (measured: `truncate -r a -r b -s +1 c` uses `b`), while clap 4
            // refuses a repeated `Set` argument outright. `scan` reads the values again in
            // argument order, so the action only has to accept them.
            Arg::new(REFERENCE)
                .short('r')
                .long(REFERENCE)
                .value_name("RFILE")
                .action(ArgAction::Append)
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString))
                .help("base size on RFILE"),
        )
        .arg(
            Arg::new(SIZE)
                .short('s')
                .long(SIZE)
                .value_name("SIZE")
                .action(ArgAction::Append)
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString))
                .help("set or adjust the file size by SIZE bytes"),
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
            Arg::new(FILES)
                .action(ArgAction::Append)
                .num_args(1..)
                .value_parser(value_parser!(OsString)),
        )
        .after_help(
            "\nA FILE argument that does not exist is created.\n\n\
             If a FILE is larger than the specified size, the extra data is lost.\n\
             If a FILE is shorter, it is extended and the sparse extended part (hole)\n\
             reads as zero bytes.\n\n\
             The SIZE argument is an integer and optional unit (example: 10K is\n\
             10*1024). Units are K,M,G,T,P,E,Z,Y,R,Q (powers of 1024) or KB,MB,...\n\
             (powers of 1000). Binary prefixes can be used, too: KiB=K, MiB=M, and so on.\n\n\
             SIZE may also be prefixed by one of the following modifying characters:\n\
             '+' extend by, '-' reduce by, '<' at most, '>' at least,\n\
             '/' round down to multiple of, '%' round up to multiple of.\n\n\
             gvnix truncate written to match GNU coreutils 9.4, from uutils/coreutils.\n",
        )
}

/// The text of `truncate --help` (stdout, exit 0) and of `truncate --version`. G11 asks for
/// every in-scope option to be listed; the wording is GNU's (the reference's own help is the
/// source, with the report links left out — NOTES.md).
pub fn help_text() -> String {
    let mut t = command().render_help().to_string();
    if !t.ends_with('\n') {
        t.push('\n');
    }
    t
}

pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Truncate as gvnix_applet_api::AppletImpl>::META)
}

/// The option table of [`command()`] — the same one the core checks the arguments with.
fn table() -> OptTable {
    OptTable::new(&command())
}

/// clap matches → typed args. clap's matches are not read (they cannot keep the order the
/// options came in, which is what the reference's single `size_mode`/`size` pair records);
/// the values come from [`scan`].
///
/// The checks after the loop, in the reference's order, each measured with the
/// `Try 'truncate --help' for more information.` line and exit 1:
///
/// 1. neither `-s` nor `-r` — `you must specify either ‘--size’ or ‘--reference’`
///    (`truncate -o` answers this one, not the `-o` one).
/// 2. `-r` with an absolute `-s` — `you must specify a relative ‘--size’ with ‘--reference’`
///    (`truncate -o -r ref -s 5` answers this one too).
/// 3. `-o` with no `-s` — `‘--io-blocks’ was specified but ‘--size’ was not`.
/// 4. no operand — `missing file operand` (`truncate -o -s 5`, `truncate -r ref`).
pub fn parse(m: &ArgMatches, c: &ParseCtx) -> Result<TruncateArgs, UsageError> {
    let _ = m;
    let s = scan(&c.args, &table());
    match s.stop {
        // A check GNU makes inside its loop. With `options_cut` (api-0.80) the core's own
        // getopt error is at a *later* argument, so this is the message GNU printed first
        // and it stands alone; without a cut the message goes to `run`, as an error record.
        Some(Stop::Fatal(msg)) if c.options_cut => return Err(UsageError::fatal(msg, 1)),
        Some(Stop::Fatal(msg)) => {
            return Ok(TruncateArgs {
                operands: s.operands,
                no_create: s.no_create,
                io_blocks: s.io_blocks,
                reference: s.reference,
                size: s.size,
                display: None,
                error: Some(msg),
            });
        }
        // A glibc option error, or `multiple relative modifiers specified`, which the
        // reference reports through `usage`, so the Try line follows and the status is 1:
        // `truncate.c`'s usage exit is `EXIT_FAILURE`, not the 2 some other utilities use
        // for a bad argument (measured for every option error; NOTES.md, "Exit status").
        Some(Stop::Usage(msg)) => return Err(UsageError::new(msg)),
        None => {}
    }
    if c.options_cut {
        // The core stops at its own error; nothing GNU checks after its loop has run.
        return Ok(TruncateArgs::default());
    }
    if let Some(d) = s.display {
        return Ok(TruncateArgs {
            display: Some(d),
            ..TruncateArgs::default()
        });
    }
    if s.size.is_none() && s.reference.is_none() {
        return Err(UsageError::new(
            "you must specify either ‘--size’ or ‘--reference’",
        ));
    }
    if s.reference.is_some() && s.size.is_some_and(|z| !z.mode.is_relative()) {
        return Err(UsageError::new(
            "you must specify a relative ‘--size’ with ‘--reference’",
        ));
    }
    if s.io_blocks && s.size.is_none() {
        return Err(UsageError::new(
            "‘--io-blocks’ was specified but ‘--size’ was not",
        ));
    }
    if s.operands.is_empty() {
        return Err(UsageError::new("missing file operand"));
    }
    Ok(TruncateArgs {
        operands: s.operands,
        no_create: s.no_create,
        io_blocks: s.io_blocks,
        reference: s.reference,
        size: s.size,
        display: None,
        error: None,
    })
}

/// How the option loop stopped.
#[derive(Debug)]
enum Stop {
    /// A glibc option error, or GNU's `usage (EXIT_FAILURE)`: printed with the Try line.
    Usage(String),
    /// A size GNU refuses: one message, exit 1, no Try line.
    Fatal(String),
}

/// The result of the replay: everything `truncate.c` keeps in its option loop.
#[derive(Debug, Default)]
struct Scan {
    no_create: bool,
    io_blocks: bool,
    reference: Option<OsString>,
    size: Option<Size>,
    operands: Vec<OsString>,
    display: Option<Display>,
    stop: Option<Stop>,
}

/// upstream: `truncate.c:265-372` (`while ((opt = getopt_long (argc, argv, "cors:", …))`),
/// as `scan` of the other file-walking applets replays it. A name the option table does not
/// know ends the loop with glibc's own wording: the core runs the same model over the
/// arguments before `parse` is called and answers with that wording itself, so keeping it
/// here is what makes the replay faithful rather than redundant.
fn scan(args: &[OsString], table: &OptTable) -> Scan {
    let mut s = Scan::default();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        i += 1;
        let b = a.as_encoded_bytes();
        // glibc's own wording quotes the argument as typed; option text is ASCII, and a
        // non-UTF-8 option name is refused the same way by the core (NOTES.md).
        let tok = String::from_utf8_lossy(b).into_owned(); // lint: allow(lossy) glibc messages
        if b == b"--" {
            // glibc's end of options: every later word is an operand.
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
                LongMatch::Ambiguous(cands) => {
                    let list: Vec<String> = cands.iter().map(|n| format!("'--{n}'")).collect();
                    s.stop = Some(Stop::Usage(format!(
                        "option '{tok}' is ambiguous; possibilities: {}",
                        list.join(" ")
                    )));
                    return s;
                }
                LongMatch::None => {
                    s.stop = Some(Stop::Usage(format!("unrecognized option '{tok}'")));
                    return s;
                }
            };
            let value: Option<&[u8]> = match (kind, inline) {
                (ValueKind::None, Some(_)) => {
                    s.stop = Some(Stop::Usage(format!(
                        "option '--{full}' doesn't allow an argument"
                    )));
                    return s;
                }
                (ValueKind::None, None) => None,
                (ValueKind::Required | ValueKind::Optional, Some(v)) => Some(v),
                (ValueKind::Required | ValueKind::Optional, None) => {
                    if i >= args.len() {
                        s.stop = Some(Stop::Usage(format!(
                            "option '--{full}' requires an argument"
                        )));
                        return s;
                    }
                    let v = args[i].as_encoded_bytes();
                    i += 1;
                    Some(v)
                }
            };
            if !s.apply(&full, value) {
                return s;
            }
            continue;
        }
        let Some(cluster) = b.strip_prefix(b"-").filter(|c| !c.is_empty()) else {
            s.operands.push(a.clone()); // an operand; GNU's getopt permutes it past options
            continue;
        };
        let mut k = 0;
        while k < cluster.len() {
            let c = cluster[k] as char;
            let kind = match table.short(c) {
                Some(kind) => kind,
                None => {
                    s.stop = Some(Stop::Usage(format!("invalid option -- '{c}'")));
                    return s;
                }
            };
            let value: Option<&[u8]> = match kind {
                ValueKind::None => None,
                ValueKind::Required | ValueKind::Optional => {
                    if k + 1 < cluster.len() {
                        // `-sSIZE`: the rest of the cluster (measured: `-sc3` →
                        // `Invalid number: ‘c3’`).
                        k += 1;
                        Some(&cluster[k..])
                    } else if i < args.len() {
                        let v = args[i].as_encoded_bytes();
                        i += 1;
                        Some(v)
                    } else {
                        s.stop = Some(Stop::Usage(format!("option requires an argument -- '{c}'")));
                        return s;
                    }
                }
            };
            if !s.apply_short(c, value) {
                return s;
            }
            match kind {
                // `-co`: a flag ends nothing, the cluster goes on.
                ValueKind::None => k += 1,
                // `-cs3`: the value ran to the end of the cluster, so the cluster did.
                ValueKind::Required | ValueKind::Optional => break,
            }
        }
    }
    s
}

/// The long name of a short option, for the messages of the table's own lookups. The table
/// says only whether a letter takes a value; the names are GNU's.
fn long_of_short(c: char) -> Option<&'static str> {
    Some(match c {
        'c' => options::NO_CREATE,
        'o' => options::IO_BLOCKS,
        'r' => options::REFERENCE,
        's' => options::SIZE,
        _ => return None,
    })
}

impl Scan {
    /// The effect of one option occurrence, reached by its long name.
    /// False ends the loop (`--help`/`--version`, or a size GNU refuses).
    fn apply(&mut self, long: &str, value: Option<&[u8]>) -> bool {
        use options::*;
        match long {
            NO_CREATE => self.no_create = true,
            IO_BLOCKS => self.io_blocks = true,
            REFERENCE => self.reference = Some(os_from_bytes(value.unwrap_or_default())),
            SIZE => return self.set_size(value.unwrap_or_default()),
            HELP => {
                self.display = Some(Display::Help);
                return false; // glibc's caller prints and exits here
            }
            VERSION => {
                self.display = Some(Display::Version);
                return false;
            }
            _ => {}
        }
        true
    }

    fn apply_short(&mut self, c: char, value: Option<&[u8]>) -> bool {
        match long_of_short(c) {
            Some(name) => self.apply(name, value),
            // The table's `short` already answered for an unknown letter.
            None => true,
        }
    }

    /// `-s SIZE`: read and checked here, where `truncate.c` hands `optarg` to
    /// `xstrtoumax` (`truncate.c:352-361`) — the last good one wins, a bad one ends the run.
    fn set_size(&mut self, value: &[u8]) -> bool {
        match parse_size_arg(value) {
            Ok((mode, v)) => {
                self.size = Some(Size { mode, value: v });
                true
            }
            Err(e) => {
                self.stop = Some(if e.usage_hint() {
                    Stop::Usage(e.message())
                } else {
                    Stop::Fatal(e.message())
                });
                false
            }
        }
    }
}

/// An `OsString` from argument bytes (the platform shim, so that a refused size is quoted
/// byte for byte as GNU quotes `optarg`).
fn os_from_bytes(b: &[u8]) -> OsString {
    crate::platform::os_from_bytes(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the core would hand `parse`: the option check of 04 §2 first, so a case that
    /// glibc rejects is rejected here too, and `options_cut` is set the way the registry
    /// sets it (registry.rs:405-417).
    fn checked(argv: &[&str]) -> (ArgMatches, ParseCtx, bool) {
        let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
        let cmd = command();
        let cut = match table().check_at(&raw) {
            Ok(_) => (raw.clone(), false),
            Err((at, _)) => (raw[..at].to_vec(), true),
        };
        let (args, options_cut) = cut;
        let m = cmd
            .clone()
            .try_get_matches_from(std::iter::once(OsString::from("truncate")).chain(args.clone()))
            .unwrap_or_else(|e| panic!("{argv:?}: {}", e.render()));
        let c = ParseCtx {
            prog: "truncate".into(),
            args,
            options_cut,
            ..Default::default()
        };
        (m, c, options_cut)
    }

    fn parsed(argv: &[&str]) -> Result<TruncateArgs, UsageError> {
        let (m, c, _) = checked(argv);
        parse(&m, &c)
    }

    /// The message of a usage error, with whether GNU adds the Try line, and the exit code.
    fn err(argv: &[&str]) -> (String, bool, u8) {
        let e = parsed(argv).expect_err("a usage error");
        (e.message.clone(), e.hint, e.code.unwrap_or(1))
    }

    /// What the core's own glibc check answers for `argv` (04 §2), which is what the user
    /// sees for an option error: `parse` is only asked about what the loop read before it.
    fn glibc(argv: &[&str]) -> String {
        let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
        table()
            .check_at(&raw)
            .err()
            .unwrap_or_else(|| panic!("{argv:?} is not an option error"))
            .1
    }

    /// The message `run` reports for a case that parses but is refused at run time.
    fn run_error(argv: &[&str]) -> Option<String> {
        parsed(argv).expect("parses").error.clone()
    }

    #[test]
    fn parses_the_card_examples() {
        // spec card §2 and §9.
        let a = parsed(&["-s", "10", "f"]).expect("-s 10 f");
        assert_eq!(
            a.size,
            Some(Size {
                mode: Mode::Absolute,
                value: 10
            })
        );
        assert_eq!(a.operands, vec![OsString::from("f")]);

        let a = parsed(&["-s", "+50", "-c", "a", "b"]).expect("-s +50 -c a b");
        assert_eq!(
            a.size,
            Some(Size {
                mode: Mode::Plus,
                value: 50
            })
        );
        assert!(a.no_create);
        assert_eq!(a.operands, vec![OsString::from("a"), OsString::from("b")]);

        let a = parsed(&["-r", "ref", "-s", "-20", "f"]).expect("-r ref -s -20 f");
        assert_eq!(a.reference, Some(OsString::from("ref")));
        assert_eq!(
            a.size,
            Some(Size {
                mode: Mode::Minus,
                value: 20
            })
        );

        let a = parsed(&["-o", "-s", "2", "f"]).expect("-o -s 2 f");
        assert!(a.io_blocks);
        assert_eq!(a.size.unwrap().value, 2);

        for (argv, want) in [
            (
                vec!["--size=10"],
                Size {
                    mode: Mode::Absolute,
                    value: 10,
                },
            ),
            (
                vec!["--size=+50"],
                Size {
                    mode: Mode::Plus,
                    value: 50,
                },
            ),
            (
                vec!["--size=-20"],
                Size {
                    mode: Mode::Minus,
                    value: 20,
                },
            ),
            (
                vec!["--size=<5"],
                Size {
                    mode: Mode::AtMost,
                    value: 5,
                },
            ),
            (
                vec!["--size=>9"],
                Size {
                    mode: Mode::AtLeast,
                    value: 9,
                },
            ),
            (
                vec!["--size=/8"],
                Size {
                    mode: Mode::RoundDown,
                    value: 8,
                },
            ),
            (
                vec!["--size=%8"],
                Size {
                    mode: Mode::RoundUp,
                    value: 8,
                },
            ),
            (
                vec!["-s", "1K"],
                Size {
                    mode: Mode::Absolute,
                    value: 1024,
                },
            ),
            (
                vec!["-s", "1KB"],
                Size {
                    mode: Mode::Absolute,
                    value: 1000,
                },
            ),
            (
                vec!["-s", "1KiB"],
                Size {
                    mode: Mode::Absolute,
                    value: 1024,
                },
            ),
        ] {
            let mut argv = argv;
            argv.push("f");
            let a = parsed(&argv).expect("--size");
            assert_eq!(a.size, Some(want), "{argv:?}");
        }
    }

    #[test]
    fn hyphen_values_and_inline_clusters_are_the_reference_forms() {
        // Measured: `truncate -s -4 f` shrinks by 4; `truncate --size -4 f` the same;
        // `truncate -s -o f` refuses `-o` as a size; `truncate -sc3 nope` refuses `c3`.
        assert_eq!(
            parsed(&["-s", "-4", "f"]).expect("-s -4").size,
            Some(Size {
                mode: Mode::Minus,
                value: 4
            })
        );
        assert_eq!(
            parsed(&["--size", "-4", "f"]).expect("--size -4").size,
            Some(Size {
                mode: Mode::Minus,
                value: 4
            })
        );
        assert_eq!(
            run_error(&["-s", "-o", "f"]).as_deref(),
            Some("Invalid number: ‘-o’")
        );
        assert_eq!(
            run_error(&["-sc3", "nope"]).as_deref(),
            Some("Invalid number: ‘c3’")
        );
        // `-r`'s value may start with `-` too (measured: `-r -4` → `cannot stat '-4'`).
        assert_eq!(
            parsed(&["-r", "-4", "-s", "+1", "f"])
                .expect("-r -4")
                .reference,
            Some(OsString::from("-4"))
        );
        // A flag takes no cluster value: `-c5` is `-c` and then an invalid option.
        assert_eq!(glibc(&["-c5", "-s", "3", "nope"]), "invalid option -- '5'");
        assert_eq!(glibc(&["-s", "5", "-4"]), "invalid option -- '4'");
    }

    #[test]
    fn the_last_option_wins() {
        // Measured on a 5-byte file: `-s 3 -s +5` gives 10, `-s +5 -s 3` gives 8.
        assert_eq!(
            parsed(&["-s", "3", "-s", "+5", "f"])
                .expect("-s twice")
                .size,
            Some(Size {
                mode: Mode::Plus,
                value: 5
            })
        );
        assert_eq!(
            parsed(&["-s", "+5", "-s", "3", "f"])
                .expect("-s twice")
                .size,
            Some(Size {
                mode: Mode::Absolute,
                value: 3
            })
        );
        // Measured: `truncate -r a -r b -s +1 c` uses `b`.
        assert_eq!(
            parsed(&["-r", "a", "-r", "b", "-s", "+1", "c"])
                .expect("-r twice")
                .reference,
            Some(OsString::from("b"))
        );
    }

    #[test]
    fn operands_keep_their_order_and_dash_is_a_file() {
        // No `+` in the optstring: options after an operand are still read, and the operand
        // order is the argument order (measured: `-s 5 a -s 10 b` sizes both to 10).
        let a = parsed(&["-s", "5", "a", "-s", "10", "b"]).expect("permuted");
        assert_eq!(a.size.unwrap().value, 10);
        assert_eq!(a.operands, vec![OsString::from("a"), OsString::from("b")]);
        for (argv, want) in [
            (vec!["-s", "5", "-"], vec!["-"]),
            (vec!["-s", "5", "--", "-weird"], vec!["-weird"]),
            (vec!["-s", "5", "--", "-4"], vec!["-4"]),
            (vec!["-s", "5", "--", "--"], vec!["--"]),
            (vec!["-s", "5", "a", "-", "b"], vec!["a", "-", "b"]),
            (vec!["-s", "5", ""], vec![""]),
            // Everything after `--` is an operand, even a word that is also an option; with
            // no size given the reference answers `you must specify either …` first, so the
            // case carries one.
            (vec!["-s", "9", "--", "-s", "5"], vec!["-s", "5"]),
        ] {
            let a = parsed(&argv).expect("operands");
            let want: Vec<OsString> = want.iter().map(OsString::from).collect();
            assert_eq!(a.operands, want, "{argv:?}");
        }
    }

    #[test]
    fn post_loop_usage_errors_carry_the_try_line() {
        // All of them exit 1 in the reference: GNU's `usage (EXIT_FAILURE)` — not 2
        // (NOTES.md, "Exit status").
        // The order the reference makes its four checks in, measured cell by cell: either
        // size-or-reference first (even with an operand: `truncate -o f` and `truncate f`
        // both say so), then the relative-with-`-r` rule (before the operand is asked for:
        // `truncate -r ref -s 5` says so and never mentions the missing operand), then
        // `-o` without `-s`, then the missing operand.
        for (argv, want) in [
            (vec![], "you must specify either ‘--size’ or ‘--reference’"),
            (
                vec!["f"],
                "you must specify either ‘--size’ or ‘--reference’",
            ),
            (
                vec!["-c", "f"],
                "you must specify either ‘--size’ or ‘--reference’",
            ),
            (
                vec!["-o", "-c", "f"],
                "you must specify either ‘--size’ or ‘--reference’",
            ),
            (
                vec!["-o", "f"],
                "you must specify either ‘--size’ or ‘--reference’",
            ),
            (
                vec!["-c"],
                "you must specify either ‘--size’ or ‘--reference’",
            ),
            (
                vec!["-o"],
                "you must specify either ‘--size’ or ‘--reference’",
            ),
            (
                vec!["--no-create"],
                "you must specify either ‘--size’ or ‘--reference’",
            ),
            (
                vec!["-o", "-r", "ref"],
                "‘--io-blocks’ was specified but ‘--size’ was not",
            ),
            (vec!["-r", "ref"], "missing file operand"),
            (vec!["-s", "5"], "missing file operand"),
            (vec!["-o", "-s", "5"], "missing file operand"),
            (vec!["-s", "+1", "-r", "ref"], "missing file operand"),
            (
                vec!["-r", "ref", "-s", "5"],
                "you must specify a relative ‘--size’ with ‘--reference’",
            ),
            (
                vec!["-r", "ref", "-s", "5", "f"],
                "you must specify a relative ‘--size’ with ‘--reference’",
            ),
            (
                vec!["-r", "ref", "-s", "1K", "f"],
                "you must specify a relative ‘--size’ with ‘--reference’",
            ),
            (
                vec!["-o", "-r", "ref", "-s", "5"],
                "you must specify a relative ‘--size’ with ‘--reference’",
            ),
        ] {
            let (m, hint, code) = err(&argv);
            assert_eq!(m, want, "{argv:?}");
            assert!(hint, "{argv:?} prints the Try line");
            assert_eq!(code, 1, "{argv:?}");
        }
        // A relative size is fine with `-r`, in every spelling; `-r` alone needs no `-s`.
        for argv in [
            vec!["-r", "ref", "-s", "+5", "f"],
            vec!["-r", "ref", "-s", "-5", "f"],
            vec!["-r", "ref", "-s", "<5", "f"],
            vec!["-r", "ref", "-s", ">5", "f"],
            vec!["-r", "ref", "-s", "/5", "f"],
            vec!["-r", "ref", "-s", "%5", "f"],
            vec!["-r", "ref", "f"],
        ] {
            assert!(parsed(&argv).is_ok(), "{argv:?}");
        }
    }

    #[test]
    fn sizes_are_refused_where_they_are_read() {
        // `<prog>: <message>`, exit 1, no Try line — the reference dies inside its loop.
        for (argv, want) in [
            (vec!["-s", "abc", "f"], "Invalid number: ‘abc’"),
            (vec!["-s", "", "f"], "Invalid number: ‘’"),
            (vec!["-s", "<", "f"], "Invalid number: ‘’"),
            (vec!["-s", "1 ", "f"], "Invalid number: ‘1 ’"),
            (vec!["-s", "1w", "f"], "Invalid number: ‘1w’"),
            (vec!["-s", "1Kb", "f"], "Invalid number: ‘1Kb’"),
            (vec!["-s", "1Kib", "f"], "Invalid number: ‘1Kib’"),
            (vec!["-s", "- 1", "f"], "Invalid number: ‘- 1’"),
            (vec!["-s", "+ 1", "f"], "Invalid number: ‘+ 1’"),
            (vec!["-s", "-K", "f"], "Invalid number: ‘-K’"),
            (vec!["-s", "<<1", "f"], "Invalid number: ‘<1’"),
            (vec!["-s", "%%4", "f"], "Invalid number: ‘%4’"),
            (vec!["-s", "</2", "f"], "Invalid number: ‘/2’"),
            (
                vec!["-s", "1Z", "f"],
                "Invalid number: ‘1Z’: Value too large for defined data type",
            ),
            (vec!["-s", "/0", "f"], "division by zero"),
            (vec!["-s", "%0", "f"], "division by zero"),
            // before the operand check and before the `-o` check (measured)
            (vec!["-s", "abc"], "Invalid number: ‘abc’"),
            (vec!["-o", "-s", "abc"], "Invalid number: ‘abc’"),
            (vec!["-r", "nosuch", "-s", "/0", "f"], "division by zero"),
        ] {
            assert_eq!(run_error(&argv).as_deref(), Some(want), "{argv:?}");
        }
        // The first bad size wins, in either order (measured).
        assert_eq!(
            run_error(&["-s", "abc", "-s", "5", "f"]).as_deref(),
            Some("Invalid number: ‘abc’")
        );
        assert_eq!(
            run_error(&["-s", "5", "-s", "x", "f"]).as_deref(),
            Some("Invalid number: ‘x’")
        );
    }

    #[test]
    fn multiple_relative_modifiers_is_a_usage_error() {
        // The one size refusal GNU reports with `usage`, so the Try line follows (measured).
        for argv in [
            vec!["-s", "<+1", "f"],
            vec!["-s", "/-2", "f"],
            vec!["-s", ">+3", "f"],
            vec!["-s", "< -1", "f"],
            vec!["-s", "% -4", "f"],
        ] {
            let (m, hint, code) = err(&argv);
            assert_eq!(m, "multiple relative modifiers specified", "{argv:?}");
            assert!(hint, "{argv:?}");
            assert_eq!(code, 1, "{argv:?}");
        }
    }

    #[test]
    fn option_errors_use_glibc_wording() {
        // The core's check prints these (04 §2); the replay of the same loop answers the
        // same words, and a cut parse says nothing the reference had not checked. Measured:
        // `-h` and `-?` are not help in the reference.
        for (argv, want) in [
            (vec!["-Q"], "invalid option -- 'Q'"),
            (vec!["-h"], "invalid option -- 'h'"),
            (vec!["-?"], "invalid option -- '?'"),
            (
                vec!["--this-arg-does-not-exist"],
                "unrecognized option '--this-arg-does-not-exist'",
            ),
            (vec!["--th"], "unrecognized option '--th'"),
            (
                vec!["--no-create=1"],
                "option '--no-create' doesn't allow an argument",
            ),
            (vec!["-s", "5", "f", "-Q"], "invalid option -- 'Q'"),
        ] {
            assert_eq!(glibc(&argv), want, "{argv:?}");
            // The same words from the replay, when it is the one that meets them.
            let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
            let s = scan(&raw, &table());
            match &s.stop {
                Some(Stop::Usage(m)) => assert_eq!(m, want, "{argv:?}"),
                other => panic!("{argv:?}: {other:?}"),
            }
        }
    }

    #[test]
    fn long_options_are_abbreviated_as_gnu_allows() {
        // `--si` is `--size` (glibc's unambiguous prefix), and the table agrees with clap.
        let a = parsed(&["--si", "5", "f"]).expect("--si");
        assert_eq!(a.size.unwrap().value, 5);
        assert_eq!(
            parsed(&["--ve"]).expect("--ve").display,
            Some(Display::Version)
        );
    }

    #[test]
    fn a_cut_parse_reports_only_what_the_loop_saw() {
        // `truncate -s abc -Q`: GNU refuses the size inside the loop, so that message is
        // the answer, with no Try line and exit 1.
        let (m, mut c, cut) = checked(&["-s", "abc", "-Q"]);
        assert!(cut);
        c.args = vec!["-s".into(), "abc".into()];
        let e = parse(&m, &c).expect_err("the size error, not -Q");
        assert_eq!(e.message, "Invalid number: ‘abc’");
        assert!(!e.hint);
        assert_eq!(e.code, Some(1));
        // A check the reference makes *after* its loop has no answer there at all, so the
        // core's own error stands.
        let (m, mut c, cut) = checked(&["-r", "ref", "-s", "5", "-Q"]);
        assert!(cut);
        c.args = vec!["-r".into(), "ref".into(), "-s".into(), "5".into()];
        assert!(parse(&m, &c).is_ok());
    }

    #[test]
    fn help_and_version_end_the_loop_and_win() {
        // Measured: `truncate --help -s %0` prints the help; `-h` and `-?` are invalid.
        assert_eq!(
            parsed(&["--help"]).expect("--help").display,
            Some(Display::Help)
        );
        assert_eq!(
            parsed(&["--version", "-s", "x", "f"])
                .expect("--version")
                .display,
            Some(Display::Version)
        );
        assert!(
            parsed(&["-s", "5", "f"])
                .expect("no display")
                .display
                .is_none()
        );
        // A refused size *before* `--help` is the answer instead (measured with `-s %0`).
        assert_eq!(
            run_error(&["-s", "x", "--help"]).as_deref(),
            Some("Invalid number: ‘x’"),
            "the loop stops before it reaches --help"
        );
        assert!(help_text().contains("--io-blocks"));
        assert!(help_text().starts_with("Usage: truncate OPTION... FILE..."));
        assert!(version_text().starts_with("truncate (gvnix, GNU coreutils compatible) 9.4\n"));
    }

    #[test]
    fn describe_names_what_the_run_will_do() {
        let a = parsed(&["-o", "-r", "ref", "-s", "<1K", "a", "b"]).expect("describe");
        assert_eq!(
            a.describe(&PlanCtx::default()),
            "truncate -o -r ref -s <1024 blocks of 2 file(s)"
        );
        let a = parsed(&["-c", "-s", "-0", "f"]).expect("describe -c");
        assert_eq!(
            a.describe(&PlanCtx::default()),
            "truncate -c -s -0 bytes of 1 file(s)"
        );
        let a = parsed(&["-s", "5", "--version"]).expect("describe --version");
        assert_eq!(
            a.describe(&PlanCtx::default()),
            "truncate --version of 0 file(s)"
        );
    }
}
