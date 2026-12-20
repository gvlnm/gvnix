//! Argument parsing: [`command`] for the core's option checks, [`help_text`]/[`version_text`],
//! and [`parse`] for the typed view.
//!
//! The option loop is replayed by [`scan`], in the order the reference's `getopt_long`
//! reaches the arguments (`coreutils-9.4/src/shred.c:1170`, optstring `"fn:s:uvxz"` — no
//! leading `+`, so options written after an operand are still read). What the reference
//! checks *while* it reads the options — `-n N` and `-s SIZE` (`xdectoumax`/`xnumtoumax`,
//! `shred.c:1190` and `1214`), `--remove=HOW` (gnulib's `XARGMATCH`, `shred.c:1224`) and a
//! second, different `--random-source` (`shred.c:1207`) — is checked here, at that point;
//! that is what `OPTIONS_IN_ORDER` (04 §2) tells the core to expect. What it checks after
//! the loop — `missing file operand` — is in [`parse`], in GNU's order.

use gvnix_applet_api::getopt::{LongMatch, OptTable, ValueKind};
use gvnix_applet_api::prelude::*;

use crate::size::{self, NumError};
use crate::upstream::shred::RemoveMethod;

/// Option ids, as [`command`] declares them — upstream's ids (`uu/shred/src/shred.rs:27`),
/// minus `WIPESYNC`: upstream declares `-u` and `--remove=HOW` as two args, GNU has one
/// option with a short and a long form (its optstring has no `u:`), so gvnix declares one
/// arg carrying both (the `ls -F` shape, `applets/ls/src/args.rs:340`).
pub mod options {
    pub const FORCE: &str = "force";
    pub const FILE: &str = "file";
    pub const ITERATIONS: &str = "iterations";
    pub const SIZE: &str = "size";
    pub const REMOVE: &str = "remove";
    pub const VERBOSE: &str = "verbose";
    pub const EXACT: &str = "exact";
    pub const ZERO: &str = "zero";
    pub const RANDOM_SOURCE: &str = "random-source";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

/// What the reference prints from inside its option loop and then exits (`--help`,
/// `--version`; `shred.c:1178` and `1241`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// Parsed arguments, in GNU's `struct Options` shape (`shred.c:130`). `error` carries a
/// value GNU refuses inside its option loop (`invalid number of passes`, `invalid file
/// size`, `multiple random sources specified`): the reference dies there with exit 1 and
/// no `Try` line, so [`crate::run`] reports it as an error record rather than a usage
/// error. `display` short-circuits the run.
#[derive(Clone, Debug)]
pub struct ShredArgs {
    /// `-f`/`--force`: chmod the file writable when opening fails with `EACCES`.
    pub force: bool,
    /// `-n`/`--iterations=N`, as typed: `None` means GNU's default of 3 (`DEFAULT_PASSES`).
    pub iterations: Option<u64>,
    /// `-s`/`--size=N`, in bytes; `None` means GNU's `-1` (the file's own size).
    pub size: Option<u64>,
    /// `-x`/`--exact`: do not round the size up to the next block.
    pub exact: bool,
    /// `-z`/`--zero`: add a final pass of zeros.
    pub zero: bool,
    /// `-v`/`--verbose`: progress on stderr.
    pub verbose: bool,
    /// `-u`/`--remove[=HOW]`; GNU's default is `remove_none` (`shred.c:1166`,
    /// `struct Options flags = { 0, }`), and `-u`/`--remove` alone mean `remove_wipesync`.
    pub remove: RemoveMethod,
    /// `--random-source=FILE`; `None` means the built-in source.
    pub random_source: Option<OsString>,
    /// The `FILE...` operands, in argv order.
    pub operands: Vec<OsString>,
    /// A `--help`/`--version` reached in the option loop: print and finish.
    pub display: Option<Display>,
    /// A value GNU refuses inside its option loop, as GNU quotes it (see [`ShredArgs`]).
    pub error: Option<String>,
}

impl Default for ShredArgs {
    fn default() -> Self {
        ShredArgs {
            force: false,
            iterations: None,
            size: None,
            exact: false,
            zero: false,
            verbose: false,
            remove: RemoveMethod::None,
            random_source: None,
            operands: Vec::new(),
            display: None,
            error: None,
        }
    }
}

/// The option set, from upstream's `uu_app()` (`uu/shred/src/shred.rs:99`) with GNU's own
/// help wording (the card: "GNU's texts"). The help text itself is [`help_text`], GNU's
/// byte for byte; this command exists for the core's checks and for `gvnix query`.
pub fn command() -> clap::Command {
    clap::Command::new("shred")
        .about(
            "Overwrite the specified FILE(s) repeatedly, in order to make it harder \
             for even very expensive hardware probing to recover the data.",
        )
        .after_help(
            "Delete FILE(s) if --remove (-u) is specified.  The default is not to remove \
             the files because it is common to operate on device files like /dev/hda, and \
             those files usually should not be removed.\n\
             The optional HOW parameter indicates how to remove a directory entry:\n\
             'unlink' => use a standard unlink call.\n\
             'wipe' => also first obfuscate bytes in the name.\n\
             'wipesync' => also sync each obfuscated byte to the device.\n\
             The default mode is 'wipesync', but note it can be expensive.",
        )
        .disable_help_flag(true)
        .disable_version_flag(true)
        .infer_long_args(true)
        .arg(
            clap::Arg::new(options::FORCE)
                .long(options::FORCE)
                .short('f')
                .help("change permissions to allow writing if necessary")
                .action(clap::ArgAction::SetTrue),
        )
        .arg(
            clap::Arg::new(options::ITERATIONS)
                .long(options::ITERATIONS)
                .short('n')
                .help("overwrite N times instead of the default (3)")
                .value_name("N")
                // The value is checked in the option loop, not here: a bad `-n` must be
                // GNU's own `invalid number of passes: ‘abc’`, not clap's message. GNU
                // overwrites `flags.n_iterations` per option, so repeats are allowed
                // (the last wins — `scan` keeps it).
                // `allow_hyphen_values`: glibc reads `-n -1`'s `-1` as the value (the
                // next argv, whatever it looks like), as `base32`'s `-w` does.
                .allow_hyphen_values(true)
                .action(clap::ArgAction::Append)
                .value_parser(clap::value_parser!(OsString)),
        )
        .arg(
            clap::Arg::new(options::SIZE)
                .long(options::SIZE)
                .short('s')
                .help("shred this many bytes (suffixes like K, M, G accepted)")
                .value_name("N")
                // `allow_hyphen_values`: glibc reads `-s -1`'s `-1` as the value (the
                // next argv, whatever it looks like), and GNU's `xnumtoumax` refuses it
                // as `invalid file size: ‘-1’` (measured).
                .allow_hyphen_values(true)
                .action(clap::ArgAction::Append)
                .value_parser(clap::value_parser!(OsString)),
        )
        .arg(
            // Declared before `remove` because GNU's `long_opts` has `random-source`
            // before `remove` (`shred.c:147-160`), and that order is what gnulib's
            // `--r` ambiguity message lists: `'--random-source' '--remove'` (measured).
            clap::Arg::new(options::RANDOM_SOURCE)
                .long(options::RANDOM_SOURCE)
                .help("get random bytes from FILE")
                .value_name("FILE")
                // `allow_hyphen_values`: glibc reads the next argv as the value whatever
                // it looks like (`--random-source -1` opens a file named `-1`).
                .allow_hyphen_values(true)
                .action(clap::ArgAction::Append)
                .value_parser(clap::value_parser!(OsString)),
        )
        .arg(
            // GNU's optstring has no `u:`, so `-u` takes no short value: only the long
            // form `--remove=HOW` carries one (`ls -F`'s shape; `INLINE_SHORT_VALUES`
            // stays empty — `applets/ls/src/lib.rs`).
            clap::Arg::new(options::REMOVE)
                .short('u')
                .long(options::REMOVE)
                .help(
                    "deallocate and remove file after overwriting (--remove=HOW: like -u \
                       but give control on HOW to delete)",
                )
                .value_name("HOW")
                .num_args(0..=1)
                .require_equals(true)
                .default_missing_value("")
                // Repeats allowed: GNU runs `XARGMATCH` per occurrence, the last valid
                // one wins (`--remove=unlink --remove=wipe` shreds with `wipe`).
                .action(clap::ArgAction::Append)
                .value_parser(clap::value_parser!(OsString)),
        )
        .arg(
            clap::Arg::new(options::VERBOSE)
                .long(options::VERBOSE)
                .short('v')
                .help("show progress")
                .action(clap::ArgAction::SetTrue),
        )
        .arg(
            clap::Arg::new(options::EXACT)
                .long(options::EXACT)
                .short('x')
                .help("do not round file sizes up to the next full block")
                .action(clap::ArgAction::SetTrue),
        )
        .arg(
            clap::Arg::new(options::ZERO)
                .long(options::ZERO)
                .short('z')
                .help("add a final overwrite with zeros to hide shredding")
                .action(clap::ArgAction::SetTrue),
        )
        .arg(
            clap::Arg::new(options::HELP)
                .long(options::HELP)
                .help("display this help and exit")
                .action(clap::ArgAction::SetTrue),
        )
        .arg(
            clap::Arg::new(options::VERSION)
                .long(options::VERSION)
                .help("output version information and exit")
                .action(clap::ArgAction::SetTrue),
        )
        .arg(
            clap::Arg::new(options::FILE)
                .action(clap::ArgAction::Append)
                .value_parser(clap::value_parser!(OsString)),
        )
}

/// GNU 9.4's `shred --help`, byte for byte (the reference in `tests/gnu-ref`), as
/// `applets/b2sum/src/args.rs` does for its own. The program name inside is `shred`, which
/// is what gvnix names the applet too.
pub fn help_text() -> String {
    r#"Usage: shred [OPTION]... FILE...
Overwrite the specified FILE(s) repeatedly, in order to make it harder
for even very expensive hardware probing to recover the data.

If FILE is -, shred standard output.

Mandatory arguments to long options are mandatory for short options too.
  -f, --force    change permissions to allow writing if necessary
  -n, --iterations=N  overwrite N times instead of the default (3)
      --random-source=FILE  get random bytes from FILE
  -s, --size=N   shred this many bytes (suffixes like K, M, G accepted)
  -u             deallocate and remove file after overwriting
      --remove[=HOW]  like -u but give control on HOW to delete;  See below
  -v, --verbose  show progress
  -x, --exact    do not round file sizes up to the next full block;
                   this is the default for non-regular files
  -z, --zero     add a final overwrite with zeros to hide shredding
      --help        display this help and exit
      --version     output version information and exit

Delete FILE(s) if --remove (-u) is specified.  The default is not to remove
the files because it is common to operate on device files like /dev/hda,
and those files usually should not be removed.
The optional HOW parameter indicates how to remove a directory entry:
'unlink' => use a standard unlink call.
'wipe' => also first obfuscate bytes in the name.
'wipesync' => also sync each obfuscated byte to the device.
The default mode is 'wipesync', but note it can be expensive.

CAUTION: shred assumes the file system and hardware overwrite data in place.
Although this is common, many platforms operate otherwise.  Also, backups
and mirrors may contain unremovable copies that will let a shredded file
be recovered later.  See the GNU coreutils manual for details.

GNU coreutils online help: <https://www.gnu.org/software/coreutils/>
Report any translation bugs to <https://translationproject.org/team/>
Full documentation <https://www.gnu.org/software/coreutils/shred>
or available locally via: info '(coreutils) shred invocation'
"#
    .to_string()
}

/// The text of `shred --version` (stdout, exit 0).
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Shred as gvnix_applet_api::AppletImpl>::META)
}

/// The option table for the replay in [`scan`], built from [`command`].
pub fn table() -> OptTable {
    OptTable::new(&command())
}

/// clap matches → typed args. clap's matches are not read (they cannot keep the order the
/// options came in, nor GNU's `XARGMATCH` wording); the values come from [`scan`].
///
/// The checks after the loop, in the reference's order, each measured with the
/// `Try 'shred --help' for more information.` line and exit 1:
///
/// 1. no operand — `missing file operand` (`shred.c:1258`, `usage (EXIT_FAILURE)`).
pub fn parse(m: &clap::ArgMatches, c: &ParseCtx) -> Result<ShredArgs, UsageError> {
    let _ = m;
    let s = scan(&c.args, &table());
    match s.stop {
        // A check GNU makes inside its loop (`xdectoumax`/`xnumtoumax`, the `STREQ`
        // guard). With `options_cut` (api-0.80) the core's own getopt error is at a
        // *later* argument, so this is the message GNU printed first and it stands alone;
        // without a cut the message goes to `run`, as an error record.
        Some(Stop::Fatal(msg)) if c.options_cut => return Err(UsageError::fatal(msg, 1)),
        Some(Stop::Fatal(msg)) => {
            return Ok(ShredArgs {
                error: Some(msg),
                ..ShredArgs::default()
            });
        }
        // A glibc option error, or a `--remove` value gnulib's `XARGMATCH` refuses: GNU
        // reports them through `usage (EXIT_FAILURE)`, so the Try line follows and the
        // status is 1.
        Some(Stop::Usage(msg)) => return Err(UsageError::new(msg)),
        None => {}
    }
    if c.options_cut {
        // The core stops at its own error; nothing GNU checks after its loop has run.
        return Ok(ShredArgs::default());
    }
    if let Some(d) = s.display {
        return Ok(ShredArgs {
            display: Some(d),
            ..ShredArgs::default()
        });
    }
    if s.operands.is_empty() {
        return Err(UsageError::new("missing file operand"));
    }
    Ok(ShredArgs {
        force: s.force,
        iterations: s.iterations,
        size: s.size,
        exact: s.exact,
        zero: s.zero,
        verbose: s.verbose,
        remove: s.remove,
        random_source: s.random_source,
        operands: s.operands,
        display: None,
        error: None,
    })
}

/// How the option loop stopped.
#[derive(Debug)]
enum Stop {
    /// A glibc option error, or GNU's `usage (EXIT_FAILURE)`: printed with the Try line.
    Usage(String),
    /// A value GNU refuses inside the loop: one message, exit 1, no Try line.
    Fatal(String),
}

/// The result of the replay: everything `shred.c` keeps in its option loop.
#[derive(Debug, Default)]
struct Scan {
    force: bool,
    iterations: Option<u64>,
    size: Option<u64>,
    exact: bool,
    zero: bool,
    verbose: bool,
    remove: RemoveMethod,
    random_source: Option<OsString>,
    operands: Vec<OsString>,
    display: Option<Display>,
    stop: Option<Stop>,
}

/// upstream: `shred.c:1170-1256` (`while ((c = getopt_long (argc, argv, "fn:s:uvxz", …))`),
/// as `scan` of the other file-walking applets replays it. A name the option table does not
/// know ends the loop with glibc's own wording: the core runs the same model over the
/// arguments before `parse` is called and answers with that wording itself, so keeping it
/// here is what makes the replay faithful rather than redundant.
///
/// The value checks happen where GNU makes them: `-n`/`-s` inside their `case` bodies
/// (`xdectoumax`/`xnumtoumax`), `--remove=HOW` by gnulib's `XARGMATCH`, and a second,
/// different `--random-source` by the `STREQ` guard (`shred.c:1207`). A refused value
/// stops the replay, so nothing after it is read — as in GNU's loop, where
/// `error (EXIT_FAILURE, …)` exits at once.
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
                // `--remove` alone: GNU's `getopt_long` hands `optarg == NULL` for an
                // optional argument written without `=`, and `shred.c:1222` reads that as
                // `remove_wipesync` (measured).
                (ValueKind::Required, None) => {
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
                (ValueKind::Optional, None) => None,
            };
            if !s.apply(&full, value) {
                return s;
            }
            continue;
        }
        let Some(cluster) = b.strip_prefix(b"-").filter(|c| !c.is_empty()) else {
            // A lone `-` is an operand (GNU's `STREQ (file[i], "-")`, `shred.c:1265`);
            // GNU's getopt permutes it past options, so options may follow (no `+`).
            s.operands.push(a.clone());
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
            // GNU's optstring has no `u:`, so `-u` never takes a value from its cluster:
            // `-ufoo` is `-u -f -o -o` (measured). Only the long form `--remove=HOW`
            // carries one. The table says `Optional` because the clap arg is
            // `num_args(0..=1)`; the short form stays a flag.
            if matches!(kind, ValueKind::Optional) {
                if !s.apply_short(c, None) {
                    return s;
                }
                k += 1;
                continue;
            }
            let value: Option<&[u8]> = match kind {
                ValueKind::None => None,
                ValueKind::Required => {
                    if k + 1 < cluster.len() {
                        // `-n5`: the rest of the cluster.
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
                ValueKind::Optional => None, // unreachable: handled above
            };
            if !s.apply_short(c, value) {
                return s;
            }
            match kind {
                // `-fv`: a flag ends nothing, the cluster goes on.
                ValueKind::None => k += 1,
                // `-n5`: the value ran to the end of the cluster, so the cluster did.
                ValueKind::Required => break,
                ValueKind::Optional => break,
            }
        }
    }
    s
}

/// The long name of a short option, for the messages of the table's own lookups. The table
/// says only whether a letter takes a value; the names are GNU's (optstring
/// `"fn:s:uvxz"`, `shred.c:1170`).
fn long_of_short(c: char) -> Option<&'static str> {
    Some(match c {
        'f' => options::FORCE,
        'n' => options::ITERATIONS,
        's' => options::SIZE,
        'u' => options::REMOVE,
        'v' => options::VERBOSE,
        'x' => options::EXACT,
        'z' => options::ZERO,
        _ => return None,
    })
}

impl Scan {
    /// The effect of one option occurrence, reached by its long name.
    /// False ends the loop (`--help`/`--version`, or a value GNU refuses).
    fn apply(&mut self, long: &str, value: Option<&[u8]>) -> bool {
        use options::*;
        match long {
            FORCE => self.force = true,
            VERBOSE => self.verbose = true,
            EXACT => self.exact = true,
            ZERO => self.zero = true,
            REMOVE => return self.set_remove(value),
            RANDOM_SOURCE => return self.set_random_source(value),
            ITERATIONS => return self.set_iterations(value),
            SIZE => return self.set_size(value),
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

    /// `-n N`: GNU's `xdectoumax (optarg, 0, MIN (ULONG_MAX, SIZE_MAX / sizeof (int)),
    /// "", _("invalid number of passes"), 0)` (`shred.c:1190`) — radix 10, no suffixes;
    /// on failure `error (EXIT_FAILURE, errno, "%s: %s", err, quote (n_str))`, no Try line.
    fn set_iterations(&mut self, value: Option<&[u8]>) -> bool {
        let value = value.unwrap_or(b"");
        match size::parse_count(value) {
            Ok(n) => {
                self.iterations = Some(n);
                true
            }
            Err(e) => {
                self.stop = Some(Stop::Fatal(value_error(
                    "invalid number of passes",
                    value,
                    e,
                )));
                false
            }
        }
    }

    /// `-s SIZE`: GNU's `xnumtoumax (optarg, 0, 0, OFF_T_MAX, "cbBkKMGTPEZYRQ0",
    /// _("invalid file size"), 0)` (`shred.c:1214`).
    fn set_size(&mut self, value: Option<&[u8]>) -> bool {
        let value = value.unwrap_or(b"");
        match size::parse_size(value) {
            Ok(n) => {
                self.size = Some(n);
                true
            }
            Err(e) => {
                self.stop = Some(Stop::Fatal(value_error("invalid file size", value, e)));
                false
            }
        }
    }

    /// `--random-source=FILE` (`shred.c:1203`): a second, different source is fatal;
    /// the same one twice is accepted (measured).
    fn set_random_source(&mut self, value: Option<&[u8]>) -> bool {
        let value = os_from_bytes(value.unwrap_or(b""));
        if let Some(prev) = &self.random_source
            && prev.as_encoded_bytes() != value.as_encoded_bytes()
        {
            self.stop = Some(Stop::Fatal("multiple random sources specified".to_string()));
            return false;
        }
        self.random_source = Some(value);
        true
    }

    /// `-u` / `--remove[=HOW]` (`shred.c:1222`): no value means `remove_wipesync`;
    /// a value goes through gnulib's `XARGMATCH` (`shred.c:1224`), whose failure is a
    /// `usage (EXIT_FAILURE)` — the message, the `Valid arguments are:` list, and GNU's
    /// Try line (all measured).
    fn set_remove(&mut self, value: Option<&[u8]>) -> bool {
        let Some(value) = value else {
            self.remove = RemoveMethod::WipeSync;
            return true;
        };
        let value = os_from_bytes(value);
        let m = xargmatch(&value);
        match m {
            RemoveMatch::Found(m) => {
                self.remove = m;
                true
            }
            RemoveMatch::Invalid | RemoveMatch::Ambiguous => {
                let kind = if m == RemoveMatch::Ambiguous {
                    "ambiguous"
                } else {
                    "invalid"
                };
                let q = quote_name(value.as_os_str(), QuoteStyle::Locale);
                self.stop = Some(Stop::Usage(format!(
                    "{kind} argument {q} for ‘--remove’\nValid arguments are:\n  - ‘unlink’\n  - ‘wipe’\n  - ‘wipesync’"
                )));
                false
            }
        }
    }
}

/// The outcome of gnulib's `XARGMATCH` over `remove_args` (`shred.c:119`: `unlink`,
/// `wipe`, `wipesync`).
#[derive(Debug, PartialEq, Eq)]
enum RemoveMatch {
    Found(RemoveMethod),
    /// No candidate starts with the argument (`argmatch.c`: `res == -1`).
    Invalid,
    /// More than one candidate starts with it and they differ (`res == -2`); the empty
    /// argument matches every candidate, so it is ambiguous (measured:
    /// `shred: ambiguous argument ‘’ for ‘--remove’`).
    Ambiguous,
}

/// gnulib's `argmatch_choice` (`coreutils-9.4/lib/argmatch.c`): the argument must be a
/// prefix of a candidate; an exact match wins at once, otherwise the first prefix match
/// stands unless a later candidate with a different value makes it ambiguous.
fn xargmatch(value: &OsString) -> RemoveMatch {
    let v = value.as_encoded_bytes();
    let candidates = [
        (b"unlink".as_slice(), RemoveMethod::Unlink),
        (b"wipe".as_slice(), RemoveMethod::Wipe),
        (b"wipesync".as_slice(), RemoveMethod::WipeSync),
    ];
    let mut res: Option<RemoveMethod> = None;
    let mut ambiguous = false;
    for (arg, method) in candidates {
        if arg.starts_with(v) {
            if arg.len() == v.len() {
                return RemoveMatch::Found(method);
            }
            match res {
                None => res = Some(method),
                Some(prev) => {
                    if prev != method {
                        ambiguous = true;
                    }
                }
            }
        }
    }
    if ambiguous {
        RemoveMatch::Ambiguous
    } else {
        res.map_or(RemoveMatch::Invalid, RemoveMatch::Found)
    }
}

/// GNU's message for a refused number: `<what>: <quoted value>`, plus the `errno` text
/// `xnumtoumax`/`xdectoumax` leaves behind (`Value too large for defined data type` for
/// `EOVERFLOW`, nothing for a malformed value — measured; `xdectoint.c:70`).
fn value_error(what: &str, value: &[u8], e: NumError) -> String {
    let q = quote_name(os_from_bytes(value).as_os_str(), QuoteStyle::Locale);
    match e {
        NumError::Overflow => format!(
            "{what}: {q}: {}",
            gvnix_applet_api::gnu::GnuParseError::Overflow
        ),
        NumError::Invalid => format!("{what}: {q}"),
    }
}

/// An `OsString` from argument bytes (the platform shim, so that a refused value is
/// quoted byte for byte as GNU quotes `optarg`).
fn os_from_bytes(b: &[u8]) -> OsString {
    crate::platform::os_from_bytes(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the core would hand `parse`: the option check of 04 §2 first, so a case that
    /// glibc rejects is rejected here too, and `options_cut` is set the way the registry
    /// sets it (registry.rs:405-417).
    fn checked(argv: &[&str]) -> (clap::ArgMatches, ParseCtx, bool) {
        let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
        let cmd = command();
        let cut = match table().check_at(&raw) {
            Ok(_) => (raw.clone(), false),
            Err((at, _)) => (raw[..at].to_vec(), true),
        };
        let (args, options_cut) = cut;
        let m = cmd
            .clone()
            .try_get_matches_from(std::iter::once(OsString::from("shred")).chain(args.clone()))
            .expect("command() must accept what the table accepts");
        let ctx = ParseCtx {
            prog: "shred".into(),
            args,
            options_cut,
            ..ParseCtx::default()
        };
        (m, ctx, options_cut)
    }

    fn parse_ok(argv: &[&str]) -> ShredArgs {
        let (m, c, _) = checked(argv);
        parse(&m, &c).expect("parse")
    }

    fn parse_err(argv: &[&str]) -> UsageError {
        let (m, c, _) = checked(argv);
        parse(&m, &c).expect_err("parse")
    }

    #[test]
    fn defaults_match_gnu() {
        let a = parse_ok(&["f"]);
        assert!(!a.force);
        assert_eq!(a.iterations, None); // GNU's default: 3, applied in run
        assert_eq!(a.size, None); // GNU's -1
        assert!(!a.exact);
        assert!(!a.zero);
        assert!(!a.verbose);
        assert_eq!(a.remove, RemoveMethod::None);
        assert_eq!(a.random_source, None);
        assert_eq!(a.operands.len(), 1);
    }

    #[test]
    fn flags_and_values() {
        let a = parse_ok(&["-fvxz", "-n", "5", "-s", "1K", "--random-source=rs", "f"]);
        assert!(a.force && a.verbose && a.exact && a.zero);
        assert_eq!(a.iterations, Some(5));
        assert_eq!(a.size, Some(1024));
        assert_eq!(a.random_source, Some(OsString::from("rs")));
    }

    #[test]
    fn iterations_last_wins() {
        // GNU overwrites `flags.n_iterations` per option, so the last `-n` wins.
        let a = parse_ok(&["-n", "2", "-n", "7", "f"]);
        assert_eq!(a.iterations, Some(7));
    }

    #[test]
    fn remove_forms() {
        assert_eq!(parse_ok(&["-u", "f"]).remove, RemoveMethod::WipeSync);
        assert_eq!(parse_ok(&["--remove", "f"]).remove, RemoveMethod::WipeSync);
        assert_eq!(
            parse_ok(&["--remove=unlink", "f"]).remove,
            RemoveMethod::Unlink
        );
        assert_eq!(parse_ok(&["--remove=wipe", "f"]).remove, RemoveMethod::Wipe);
        assert_eq!(
            parse_ok(&["--remove=wipesync", "f"]).remove,
            RemoveMethod::WipeSync
        );
        // `-ufoo` is `-u -f -o -o`, not `-u` with value `foo` (optstring has no `u:`).
        // The table's walk stops at the optional `-u`, so the core's clap check answers
        // with glibc's own wording for the stray `o` (registry.rs `clap_message`).
        let out = gvnix_applet_api::testing::run::<crate::Shred>(&["-ufo", "f"], b"");
        assert_eq!(out.code, 1);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains("invalid option -- 'o'"), "{err}");
        // A valid cluster after `-u` keeps going: `-uv` is `-u -v`.
        let a = parse_ok(&["-uv", "f"]);
        assert_eq!(a.remove, RemoveMethod::WipeSync);
        assert!(a.verbose);
    }

    #[test]
    fn bad_iterations_are_fatal_errors() {
        // Measured: `shred -n abc f` → `shred: invalid number of passes: ‘abc’`, exit 1,
        // no Try line.
        let a = parse_ok(&["-n", "abc", "f"]);
        assert_eq!(a.error.as_deref(), Some("invalid number of passes: ‘abc’"));
        let a = parse_ok(&["-n", "99999999999999999999", "f"]);
        assert_eq!(
            a.error.as_deref(),
            Some(
                "invalid number of passes: ‘99999999999999999999’: Value too large for defined data type"
            )
        );
        // `-n 0` is valid (pitfall 4).
        let a = parse_ok(&["-n", "0", "f"]);
        assert_eq!(a.iterations, Some(0));
        assert!(a.error.is_none());
    }

    #[test]
    fn bad_size_is_fatal_error() {
        let a = parse_ok(&["-s", "abc", "f"]);
        assert_eq!(a.error.as_deref(), Some("invalid file size: ‘abc’"));
        let a = parse_ok(&["-s", "1Z", "f"]);
        assert_eq!(
            a.error.as_deref(),
            Some("invalid file size: ‘1Z’: Value too large for defined data type")
        );
    }

    #[test]
    fn duplicate_random_source() {
        // Measured: identical twice is accepted; different twice is fatal.
        let a = parse_ok(&[
            "--random-source=/dev/zero",
            "--random-source=/dev/zero",
            "f",
        ]);
        assert!(a.error.is_none());
        let a = parse_ok(&["--random-source=a", "--random-source=b", "f"]);
        assert_eq!(
            a.error.as_deref(),
            Some("multiple random sources specified")
        );
    }

    #[test]
    fn remove_argmatch_messages() {
        let e = parse_err(&["--remove=bogus", "f"]);
        assert!(e.hint); // the Try line
        assert!(
            e.message
                .starts_with("invalid argument ‘bogus’ for ‘--remove’")
        );
        assert!(e.message.contains("Valid arguments are:"));
        let e = parse_err(&["--remove=w", "f"]);
        assert!(
            e.message
                .starts_with("ambiguous argument ‘w’ for ‘--remove’")
        );
        // The empty value matches every candidate: ambiguous, not invalid (measured).
        let e = parse_err(&["--remove=", "f"]);
        assert!(
            e.message
                .starts_with("ambiguous argument ‘’ for ‘--remove’")
        );
    }

    #[test]
    fn help_and_version_stop_the_loop() {
        let a = parse_ok(&["--help", "-n", "abc"]);
        assert_eq!(a.display, Some(Display::Help));
        // The `-n` error comes first: GNU dies inside the loop before `--help`.
        let a = parse_ok(&["-n", "abc", "--help"]);
        assert_eq!(a.display, None);
        assert_eq!(a.error.as_deref(), Some("invalid number of passes: ‘abc’"));
        let a = parse_ok(&["--version"]);
        assert_eq!(a.display, Some(Display::Version));
    }

    #[test]
    fn missing_operand_is_usage() {
        let e = parse_err(&[]);
        assert_eq!(e.message, "missing file operand");
        assert!(e.hint);
        // `-n 0` is valid, but still no operand.
        let e = parse_err(&["-n", "0"]);
        assert_eq!(e.message, "missing file operand");
    }

    #[test]
    fn a_hyphen_value_belongs_to_its_option() {
        // glibc reads the next argv as the value of an option that takes one, whatever
        // it looks like (measured: `shred -s -1 input` is `invalid file size: ‘-1’`,
        // `shred -n -1 input` is `invalid number of passes: ‘-1’`).
        let a = parse_ok(&["-s", "-1", "f"]);
        assert_eq!(a.error.as_deref(), Some("invalid file size: ‘-1’"));
        let a = parse_ok(&["-n", "-1", "f"]);
        assert_eq!(a.error.as_deref(), Some("invalid number of passes: ‘-1’"));
    }

    #[test]
    fn the_r_ambiguity_lists_gnus_long_opts_order() {
        // glibc lists the possibilities in `long_opts` order (`shred.c:147-160`):
        // `random-source` before `remove` (measured `shred --r`).
        let err = table()
            .check_at(&[OsString::from("--r")])
            .expect_err("ambiguous");
        assert_eq!(
            err.1,
            "option '--r' is ambiguous; possibilities: '--random-source' '--remove'"
        );
    }

    #[test]
    fn dash_is_an_operand() {
        let a = parse_ok(&["-"]);
        assert_eq!(a.operands, vec![OsString::from("-")]);
    }

    #[test]
    fn double_dash_ends_options() {
        let a = parse_ok(&["--", "-n", "f"]);
        assert_eq!(a.operands, vec![OsString::from("-n"), OsString::from("f")]);
        assert_eq!(a.iterations, None);
    }

    #[test]
    fn operands_do_not_end_the_loop() {
        // GNU's optstring has no `+`: options after an operand are still read.
        let a = parse_ok(&["f", "-n", "5"]);
        assert_eq!(a.iterations, Some(5));
        assert_eq!(a.operands, vec![OsString::from("f")]);
    }

    #[test]
    fn help_text_lists_every_in_scope_option() {
        // G11's check, on the text gvnix prints.
        let h = help_text();
        for o in [
            "-f",
            "--force",
            "-n",
            "--iterations",
            "--random-source",
            "-s",
            "--size",
            "-u",
            "--remove",
            "-v",
            "--verbose",
            "-x",
            "--exact",
            "-z",
            "--zero",
            "--help",
            "--version",
        ] {
            assert!(h.contains(o), "help does not list {o}");
        }
    }
}
