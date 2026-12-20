//! The command line: `command()` from upstream's `uu_app()` with GNU's option order and
//! wording, and `parse()` for what only GNU's option loop knows (04 §2).
//!
//! GNU reads `ln`'s options with `getopt_long (argc, argv, "bdfinrst:vFLPS:T", long_options,
//! NULL)` (`ln.c:491-493`, `long_options` at `ln.c:91-109`). The optstring has no `+`, so
//! options are recognised after operands (`ln a b -s` sets `-s`) and an option-looking word
//! is an option; no `trailing_var_arg`, like `dirname` and unlike `basename`.
//!
//! `case 't':` (`ln.c:529-543`) inspects an option value *inside* that loop, so this applet
//! opts into `AppletImpl::OPTIONS_IN_ORDER` and `parse()` splits its checks where the
//! reference does (04 §2, "Value errors before a later getopt error"). The list, with the
//! line each check sits at, is `NOTES.md` → "In-loop and post-loop checks".

use gvnix_applet_api::prelude::*;

// The option ids, taken from upstream (`src/uu/ln/src/ln.rs:110-121`) so `command()` and
// `parse()` read as upstream's. `HELP`/`VERSION` are ours: upstream gets those from clap.
mod options {
    pub const BACKUP: &str = "backup";
    pub const BACKUP_NO_ARG: &str = "backup-no-arg";
    pub const DIRECTORY: &str = "directory";
    pub const NO_DEREFERENCE: &str = "no-dereference";
    pub const NO_TARGET_DIRECTORY: &str = "no-target-directory";
    pub const FORCE: &str = "force";
    pub const INTERACTIVE: &str = "interactive";
    pub const SUFFIX: &str = "suffix";
    pub const TARGET_DIRECTORY: &str = "target-directory";
    pub const LOGICAL: &str = "logical";
    pub const PHYSICAL: &str = "physical";
    pub const RELATIVE: &str = "relative";
    pub const SYMBOLIC: &str = "symbolic";
    pub const VERBOSE: &str = "verbose";
    pub const FILES: &str = "files";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

/// What a `--help`/`--version` option asks for: glibc prints it from inside the option
/// loop and exits (`ln.c:554-555`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// The validated arguments. The field names are GNU's variables where they exist
/// (`ln.c:46-89`), so `run.rs` reads as the C does.
#[derive(Clone, Debug)]
pub struct LnArgs {
    /// `file`/`n_files`: the operands after `--`, in order (`ln.c:562-563`).
    pub files: Vec<OsString>,
    /// `symbolic_link` (`ln.c:50`, set by `-s` at `ln.c:526-528`).
    pub symbolic: bool,
    /// `remove_existing_files` (`ln.c:62`, set by `-f` at `ln.c:506-509`).
    pub force: bool,
    /// `dereference_dest_dir_symlinks = false` (`ln.c:76-80`, set by `-n` at `ln.c:517-519`).
    pub no_dereference: bool,
    /// `relative` (`ln.c:53`, set by `-r` at `ln.c:523-525`).
    pub relative: bool,
    /// `target_directory` (`ln.c:529-543`), as given. Its directory check happens in the
    /// option loop, which needs the file system, so `run.rs` performs it first.
    pub target_directory: Option<OsString>,
    /// Set when `-t` was given more than once: `case 't': if (target_directory) error
    /// (EXIT_FAILURE, 0, "multiple target directories specified")` (`ln.c:530-531`). The
    /// second occurrence is refused *where it is read*, which is after the first
    /// occurrence's `stat`/`S_ISDIR` (`ln.c:534-541`) — a question `parse()` cannot ask
    /// (04 §3). So the fact travels here and `run()` reports it after that `stat`, in the
    /// loop's own order; only under a cut, where the first value is never reached again,
    /// does `parse()` answer it itself.
    pub multiple_target_dirs: bool,
    /// `no_target_directory` (`ln.c:475`, set by `-T` at `ln.c:544-546`).
    pub no_target_dir: bool,
    /// `logical` (`ln.c:56`, `-L`/`-P` at `ln.c:514-516, 520-522`); the default is
    /// physical because `LINK_FOLLOWS_SYMLINKS` is 0 in the reference build (`ln.c:56`,
    /// and `--help`: "defaulting to -P").
    pub logical: bool,
    /// `verbose` (`ln.c:65`, set by `-v` at `ln.c:547-549`).
    pub verbose: bool,
    /// The checks `ln.c` makes after its option loop (`ln.c:565-596`), computed here in
    /// GNU's order and reported by `run()`. `case 't':` inspects `-t`'s value *inside*
    /// the loop (`ln.c:529-543`) and needs the file system, which `parse()` does not
    /// reach (04 §3); the `-t` check therefore precedes every post-loop check
    /// (REVIEW.md round 1, item 4), and the answer travels here.
    pub post: Option<UsageError>,
    /// Set instead when `--help`/`--version` was the option acted on.
    pub display: Option<Display>,
}

// upstream: src/uu/ln/src/ln.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uu_app`,
// lines 158-256), adapted: the options are declared in GNU's `long_options` order
// (`ln.c:91-109`) instead of upstream's, because the core's usage check lists ambiguous
// possibilities in declaration order (04 §2); the help strings and the usage lines are
// GNU's (`ln.c:402-463`); `-d`/`-F`/`--directory` is commented out upstream and is a GNU
// option, so it is declared here (out of scope, refused in `parse()`); no
// `overrides_with`/`requires` (option conflicts follow the command-line order and GNU's own
// messages, so they are decided in `parse()`); no clap `required(true)`/`num_args(1..)` on
// the operands (zero operands is GNU's `missing file operand`, not clap's error); and
// `--help`/`--version` are `SetTrue` flags with the ids the core recognises (04 §2).
// Kept from upstream: `infer_long_args(true)`, the option ids and value names, `-S`'s
// `allow_hyphen_values(true)`, `--backup`'s `require_equals(true).num_args(0..=1)`, and
// `ValueHint::AnyPath`/`DirPath`.
pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("ln")
        .about(concat!(
            "In the 1st form, create a link to TARGET with the name LINK_NAME.\n",
            "In the 2nd form, create a link to TARGET in the current directory.\n",
            "In the 3rd and 4th forms, create links to each TARGET in DIRECTORY.\n",
            "Create hard links by default, symbolic links with --symbolic.\n",
            "By default, each destination (name of new link) should not already exist.\n",
            "When creating hard links, each TARGET must exist.  Symbolic links\n",
            "can hold arbitrary text; if later resolved, a relative link is\n",
            "interpreted in relation to its parent directory."
        ))
        .override_usage(concat!(
            "ln [OPTION]... [-T] TARGET LINK_NAME\n",
            "  or:  ln [OPTION]... TARGET\n",
            "  or:  ln [OPTION]... TARGET... DIRECTORY\n",
            "  or:  ln [OPTION]... -t DIRECTORY TARGET..."
        ))
        // the usage lines first, then the description, then the options, as GNU prints them
        .help_template("{usage-heading} {usage}\n\n{about-with-newline}\n{options}\n{after-help}")
        .disable_help_flag(true)
        .disable_version_flag(true)
        // glibc lets any option be repeated (`ln -P -L -P` is three `case`s in one loop), so
        // clap must not complain; `-t` is still read with `ArgAction::Append` because GNU
        // reports a second one (`ln.c:530-531`) rather than letting the last win, and the
        // other value-taking options are Append so a repeated `-S`/`--backup` never reaches
        // clap's own "cannot be used multiple times" error either (those are refused in
        // `parse()`).
        .args_override_self(true)
        .infer_long_args(true)
        .after_help(concat!(
            "The backup suffix is '~', unless set with --suffix or SIMPLE_BACKUP_SUFFIX.\n",
            "The version control method may be selected via the --backup option or through\n",
            "the VERSION_CONTROL environment variable.  Here are the values:\n",
            "\n",
            "  none, off       never make backups (even if --backup is given)\n",
            "  numbered, t     make numbered backups\n",
            "  existing, nil   numbered if numbered backups exist, simple otherwise\n",
            "  simple, never   always make simple backups\n",
            "\n",
            "Using -s ignores -L and -P.  Otherwise, the last option specified controls\n",
            "behavior when a TARGET is a symbolic link, defaulting to -P."
        ))
        .arg(
            Arg::new(BACKUP)
                .long(BACKUP)
                .display_order(1)
                .help("make a backup of each existing destination file")
                .require_equals(true)
                .num_args(0..=1)
                .action(ArgAction::Append)
                .value_name("CONTROL")
                .value_parser(value_parser!(OsString)),
        )
        .arg(
            Arg::new(BACKUP_NO_ARG)
                .short('b')
                .display_order(2)
                .help("like --backup but does not accept an argument")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(DIRECTORY)
                .short('d')
                .visible_short_alias('F')
                .long(DIRECTORY)
                .display_order(3)
                .help("allow the superuser to attempt to hard link directories \
                       (note: will probably fail due to system restrictions, even for the superuser)")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(NO_DEREFERENCE)
                .short('n')
                .long(NO_DEREFERENCE)
                .display_order(7)
                .help("treat LINK_NAME as a normal file if it is a symbolic link to a directory")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(NO_TARGET_DIRECTORY)
                .short('T')
                .long(NO_TARGET_DIRECTORY)
                .display_order(13)
                .help("treat LINK_NAME as a normal file always")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(FORCE)
                .short('f')
                .long(FORCE)
                .display_order(4)
                .help("remove existing destination files")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(INTERACTIVE)
                .short('i')
                .long(INTERACTIVE)
                .display_order(5)
                .help("prompt whether to remove destinations")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(SUFFIX)
                .short('S')
                .long(SUFFIX)
                .display_order(11)
                .help("override the usual backup suffix")
                .action(ArgAction::Append)
                .value_name("SUFFIX")
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString)),
        )
        .arg(
            Arg::new(TARGET_DIRECTORY)
                .short('t')
                .long(TARGET_DIRECTORY)
                .display_order(12)
                .help("specify the DIRECTORY in which to create the links")
                .action(ArgAction::Append)
                .value_name("DIRECTORY")
                // glibc takes the next argument as `-t`'s value whatever it looks like
                // (`ln.c:529-543`: `case 't':` is inside the option loop, so `-t` never
                // sees getopt re-read the word: `ln -t -f` has the directory name `-f`
                // and GNU answers `failed to access '-f'`; same for `-t -Q`, `-t --`,
                // `-t --bogus` and `--target-directory -x`). Without this clap refuses
                // the value with its own text, which is not GNU's.
                .allow_hyphen_values(true)
                .value_hint(clap::ValueHint::DirPath)
                .value_parser(value_parser!(OsString)),
        )
        .arg(
            Arg::new(LOGICAL)
                .short('L')
                .long(LOGICAL)
                .display_order(6)
                .help("dereference TARGETs that are symbolic links")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(PHYSICAL)
                .short('P')
                .long(PHYSICAL)
                .display_order(8)
                .help("make hard links directly to symbolic links")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(RELATIVE)
                .short('r')
                .long(RELATIVE)
                .display_order(9)
                .help("with -s, create links relative to link location")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(SYMBOLIC)
                .short('s')
                .long(SYMBOLIC)
                .display_order(10)
                .help("make symbolic links instead of hard links")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(VERBOSE)
                .short('v')
                .long(VERBOSE)
                .display_order(14)
                .help("print name of each linked file")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(HELP)
                .long(HELP)
                .display_order(15)
                .help("display this help and exit")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(VERSION)
                .long(VERSION)
                .display_order(16)
                .help("output version information and exit")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(FILES)
                .action(ArgAction::Append)
                .value_hint(clap::ValueHint::AnyPath)
                .value_parser(value_parser!(OsString)),
        )
}

/// `--backup`/`-b`, `-S`/`--suffix`, `-i`/`--interactive` and `-d`/`-F`/`--directory` are
/// out of scope for the pilot (spec card §3): they stay in `--help`, and `parse()` refuses
/// them the way the core refuses an unknown option.
///
/// The message names the spelling the user wrote (`-i` and `--interactive` both give their
/// own text), the way the core names an option the user typed (04 §2).
const OUT_OF_SCOPE: &[(&str, &[char], &[&str], bool)] = &[
    (options::INTERACTIVE, &['i'], &["interactive"], false),
    (options::BACKUP, &[], &["backup"], true),
    (options::BACKUP_NO_ARG, &['b'], &[], false),
    (options::SUFFIX, &['S'], &["suffix"], true),
    (options::DIRECTORY, &['d', 'F'], &["directory"], false),
];

/// Whether the option was given. A flag is a `SetTrue` action; an option with a value is
/// `Append`, so that a second `-t` is visible as GNU's error rather than clap's
/// "cannot be used multiple times", and `--backup` without its optional value still counts.
fn given(id: &str, m: &ArgMatches) -> bool {
    let value = OUT_OF_SCOPE.iter().any(|o| o.0 == id && o.3);
    if value {
        m.get_many::<OsString>(id).is_some()
    } else {
        m.get_flag(id)
    }
}

/// How the arguments spell the option `id`: the user's own text, as GNU's messages do.
fn spelling(id: &str, args: &[OsString]) -> String {
    let (shorts, longs): (&[char], &[&str]) = OUT_OF_SCOPE
        .iter()
        .find(|o| o.0 == id)
        .map_or((&[], &[]), |o| (o.1, o.2));
    for a in args {
        let s = a.to_string_lossy(); // lint: allow(lossy) naming an option in a message
        if let Some(rest) = s.strip_prefix("--") {
            let rest = rest.split('=').next().unwrap_or("");
            if longs
                .iter()
                .any(|l| l.starts_with(rest) && !rest.is_empty())
            {
                return format!("--{rest}");
            }
        } else if let Some(rest) = s.strip_prefix('-') {
            if rest.is_empty() {
                continue;
            }
            if rest.chars().any(|c| shorts.contains(&c)) {
                let c = rest.chars().find(|c| shorts.contains(c)).unwrap_or('-');
                return format!("-{c}");
            }
        }
    }
    shorts.first().map_or_else(
        || format!("--{}", longs.first().copied().unwrap_or("")),
        |c| format!("-{c}"),
    )
}

/// The order GNU's option loop applies the flags in is the order they appear (04 §2), which
/// is what `m.indices_of` gives: `logical` is set by `-L` and cleared by `-P`
/// (`ln.c:514-516, 520-522`), so the last of the two wins, and `-s` ignores them
/// (`ln.c:457`: "Using -s ignores -L and -P").
fn occurrences_last(m: &ArgMatches, logical: &str, physical: &str) -> bool {
    let mut events: Vec<(usize, bool)> = Vec::new();
    for (id, value) in [(logical, true), (physical, false)] {
        // an id never given on the command line has no index at all
        if m.value_source(id) != Some(clap::parser::ValueSource::CommandLine) {
            continue;
        }
        if let Some(idx) = m.indices_of(id) {
            events.extend(idx.zip(std::iter::repeat(value)));
        }
    }
    events.sort_by_key(|e| e.0);
    events.last().is_some_and(|e| e.1)
}

pub fn parse(m: &ArgMatches, c: &ParseCtx) -> Result<LnArgs, UsageError> {
    use options::*;
    // The checks below sit where `ln.c` runs them: inside its option loop,
    // `while ((c = getopt_long (argc, argv, "bdfinrst:vFLPS:T", long_options, nullptr))
    // != -1)` at `ln.c:491-560`, or after it. This applet opts into
    // `AppletImpl::OPTIONS_IN_ORDER` (`src/lib.rs`, api-0.80, 04 §2 "Value errors before
    // a later getopt error") because `case 't':` (`ln.c:529-543`) is the one place GNU
    // inspects an option *value* while reading the options: a second `-t` is refused
    // there, and so is a value that is not a directory. When the core's option-table
    // check fails at an argument, it calls `parse()` again with the arguments before it
    // and `ctx.options_cut` set (`crates/gvnix-applet-api/src/registry.rs:217-234`); an
    // `Err` returned there is printed instead of getopt's message and an `Ok` value is
    // dropped (`crates/gvnix-applet-api/src/ctx.rs:57`). NOTES.md, "In-loop and post-loop
    // checks", is the full division; the branches below follow its rows.
    let display = if m.get_flag(HELP) {
        Some(Display::Help)
    } else if m.get_flag(VERSION) {
        Some(Display::Version)
    } else {
        None
    };

    let target_directories: Vec<OsString> = m
        .get_many::<OsString>(TARGET_DIRECTORY)
        .map(|v| v.cloned().collect())
        .unwrap_or_default();
    // `case 't': if (target_directory) error (EXIT_FAILURE, 0, "multiple target directories
    // specified")` (`ln.c:530-531`) — a `die()` inside the loop, so it comes before
    // `--help` (`ln.c:554`) and before every operand rule: no "Try" line, status 1. It is
    // *carried* rather than returned, because the loop reaches it only after the first
    // value's `stat`/`S_ISDIR` (`ln.c:534-541`), which `parse()` cannot ask: `ln -t nope
    // -t d` is `failed to access 'nope'` in GNU (REVIEW.md round 1, item 4; golden
    // `ln-order-t-first-value-before-multiple`). Under a cut the first value's check is
    // never reached again — the core prints its getopt error and the run does not happen —
    // so there the answer is returned as it was (goldens `ln-order-t-twice-*`).
    let multiple_target_dirs = target_directories.len() > 1;
    if multiple_target_dirs && c.options_cut {
        return Err(UsageError::fatal(
            "multiple target directories specified",
            1,
        ));
    }
    // The other half of `case 't'` is `stat (optarg, &st)` (`ln.c:534-541`), which
    // needs the file system `parse()` does not have (04 §3): `run.rs:check_target_dir`
    // answers it, and under a cut the core's getopt error is all that prints
    // (goldens `ln-order-t-not-a-directory-*`, NOTES.md, CONTRACT_REQUEST.md §4).
    let target_directory = target_directories.into_iter().next();

    let files: Vec<OsString> = m
        .get_many::<OsString>(FILES)
        .map(|v| v.cloned().collect())
        .unwrap_or_default();
    // Everything else the loop stores is read here in order, then checked after the
    // loop's own rules (the values are only stored by `ln.c`, never validated).
    let symbolic = m.get_flag(SYMBOLIC);
    let relative = m.get_flag(RELATIVE);
    let no_target_dir = m.get_flag(NO_TARGET_DIRECTORY);
    let mut a = LnArgs {
        files,
        symbolic,
        force: m.get_flag(FORCE),
        no_dereference: m.get_flag(NO_DEREFERENCE),
        relative,
        target_directory,
        no_target_dir,
        logical: occurrences_last(m, LOGICAL, PHYSICAL),
        verbose: m.get_flag(VERBOSE),
        display,
        post: None,
        multiple_target_dirs,
    };

    // `case_GETOPT_HELP_CHAR`/`case_GETOPT_VERSION_CHAR` (`ln.c:554-555`) print from
    // inside the loop and exit, so nothing after them is acted on: no flag, no operand
    // rule, and no refusal of an option GNU accepts (`ln -i --help` prints the help,
    // measured) — which is why the §3 refusals are below this point. A `-t` that came
    // first *was* checked in the loop, so it survives for `run.rs:check_target_dir`,
    // which runs it before printing: `ln -t f --help` reports the target, `ln --help -t
    // f` prints the help (both measured).
    if let Some(d) = a.display {
        return Ok(LnArgs {
            files: a.files,
            symbolic: false,
            force: false,
            no_dereference: false,
            relative: false,
            target_directory: a.target_directory,
            no_target_dir: false,
            logical: false,
            verbose: false,
            display: Some(d),
            post: None,
            multiple_target_dirs: a.multiple_target_dirs,
        });
    }

    // Under a cut the reference is still inside its option loop: it has read these
    // arguments and no further one, so every check it makes after the loop — the operand
    // rules (`ln.c:565-569`), `-r` without `-s` (571-572), `-T` (580-596) — and this
    // applet's refusal of spec card §3 flags, which GNU's loop accepts silently, are
    // never reached. The core prints its getopt error for that argument instead.
    if c.options_cut {
        return Ok(a);
    }

    // Spec card §3 (`-i/--interactive`, `-b`/`--backup`, `-S/--suffix`, `-d`/`-F`
    // `--directory`): listed in `--help`, refused here. GNU's loop reads them
    // (`ln.c:497-513, 550-553`) and never complains, so under a cut they are not
    // reported at all; here they are refused after the loop's `--help` rule, the way
    // the core refuses an option the user wrote (`UsageError::unsupported`).
    //
    // A carried `case 't':` repeat is one of the loop's *own* checks (`ln.c:530-531`),
    // and the loop ends before anything after it: `ln -t d -t d2 -i` is GNU's "multiple
    // target directories specified", not the refusal (golden `ln-order-t-twice-refused-
    // flag`, recorded from GNU). So the refusals are asked only when nothing of the loop
    // is still outstanding; `run()` reports the carried repeat before any of them.
    if !multiple_target_dirs {
        for (id, _, _, _) in OUT_OF_SCOPE {
            if given(id, m) {
                return Err(UsageError::unsupported(&spelling(id, &c.args)));
            }
        }
    }

    // The three checks `ln.c` makes after its option loop — `missing file operand`
    // (`ln.c:565-569`), `cannot do --relative without --symbolic` (`:571-572`), the
    // `-T` block (`:580-596`) — are computed here, in that order, but *carried*, not
    // returned: `case 't':` inspects `-t`'s value inside the loop (`ln.c:529-543`),
    // which needs the file system `parse()` does not have, and that check comes before
    // every post-loop check (REVIEW.md round 1, item 4). `run()` reports the carried
    // error after its `check_target_dir`, in this same order.
    a.post = post_loop_checks(&a);

    Ok(a)
}

/// The first of the post-loop checks (`ln.c:565-596`) that applies, in GNU's order:
/// each of them ends the run (`usage (EXIT_FAILURE)` with the "Try" line, or a `die()`
/// without one), so only the first one reached is ever seen. `run()` prints it after
/// `check_target_dir` with the core's own usage rendering (`args.post`).
fn post_loop_checks(a: &LnArgs) -> Option<UsageError> {
    // `if (n_files <= 0) { error (0, 0, "missing file operand"); usage (EXIT_FAILURE); }`
    // (`ln.c:565-569`): `usage (EXIT_FAILURE)` is status 1, not 2.
    if a.files.is_empty() {
        return Some(UsageError::new("missing file operand").with_code(1));
    }

    // `if (relative && !symbolic_link) error (EXIT_FAILURE, 0, "cannot do --relative
    // without --symbolic")` (`ln.c:571-572`) — a `die()`, no "Try" line. Upstream asks
    // clap for it instead (`ln.rs:238`: `.requires(options::SYMBOLIC)`).
    if a.relative && !a.symbolic {
        return Some(UsageError::fatal(
            "cannot do --relative without --symbolic",
            1,
        ));
    }

    // `if (no_target_directory) { if (target_directory) error (EXIT_FAILURE, 0, "cannot
    // combine --target-directory and --no-target-directory") ... }` (`ln.c:580-596`):
    // all a `die()` (no "Try"), status 1; the operand counts name `file[n_files-1]`
    // and `file[2]` (`ln.c:588-594`).
    if a.no_target_dir {
        if a.target_directory.is_some() {
            return Some(UsageError::fatal(
                "cannot combine --target-directory and --no-target-directory",
                1,
            ));
        }
        if a.files.len() != 2 {
            if a.files.len() < 2 {
                // `missing destination file operand after %s` (`ln.c:588-591`)
                return Some(
                    UsageError::new(format!(
                        "missing destination file operand after {}",
                        quoteaf(&a.files[0])
                    ))
                    .with_code(1),
                );
            }
            // `extra operand %s`, naming `file[2]` (`ln.c:592-594`)
            return Some(
                UsageError::new(format!("extra operand {}", quoteaf(&a.files[2]))).with_code(1),
            );
        }
    }
    None
}

/// `quoteaf` of an operand: `shell-escape-always` (src/system.h:820-826), what `ln` uses for
/// every name in its messages (`quotef`, which quotes only when needed, appears in two
/// messages that name a file, and `run.rs` uses `QuoteStyle::ShellEscape` for those).
pub(crate) fn quoteaf(s: &OsStr) -> String {
    quote_name(s, QuoteStyle::ShellEscapeAlways)
}

/// The text of `ln --help`: gvnix's rendering of `command()`, whose usage lines, option
/// rows and help strings are GNU's (`ln.c:402-463`). See NOTES.md.
pub fn help_text() -> String {
    command().render_help().to_string()
}

/// The text of `ln --version` (stdout, exit 0). GNU prints its package and copyright;
/// gvnix names itself, as the other applets do.
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Ln as gvnix_applet_api::AppletImpl>::META)
}

/// The matches the core would hand `parse()` for a vector it accepts — its own check, then
/// clap (04 §2). Vectors the core rejects are not reachable this way, so their usage errors
/// are tested through `gvnix_applet_api::testing::run`, which runs the check.
#[cfg(test)]
pub(crate) fn matches_for(args: &[&str]) -> ArgMatches {
    command()
        .try_get_matches_from(std::iter::once("ln").chain(args.iter().copied()))
        .unwrap_or_else(|e| panic!("clap must accept {args:?}: {e}"))
}

/// What the core hands `parse()` (04 §8). The tests build it as the core does.
#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "ln".into(),
        args: args.iter().map(OsString::from).collect(),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> LnArgs {
        parse(&matches_for(args), &ctx_for(args)).expect("parse")
    }

    fn err(args: &[&str]) -> UsageError {
        parse(&matches_for(args), &ctx_for(args)).expect_err("usage error")
    }

    /// The post-loop check `parse()` carries for a vector (REVIEW.md round 1, item 4):
    /// these are never an `Err` from `parse()` any more — `run()` reports them, after
    /// `check_target_dir`. `post_of` is the test's view of that field.
    fn post_of(args: &[&str]) -> UsageError {
        parse(&matches_for(args), &ctx_for(args))
            .expect("parse carries it")
            .post
            .expect("post-loop check")
    }

    /// G3 item 1: every in-scope flag on its own (spec card §2).
    #[test]
    fn every_in_scope_flag_is_parsed() {
        let d = p(&["t"]);
        assert!(
            !(d.symbolic
                || d.force
                || d.no_dereference
                || d.relative
                || d.verbose
                || d.no_target_dir
                || d.logical),
            "the default is a plain hard link"
        );
        assert!(p(&["-s", "a", "b"]).symbolic);
        assert!(p(&["--symbolic", "a", "b"]).symbolic);
        assert!(p(&["-f", "a", "b"]).force);
        assert!(p(&["--force", "a", "b"]).force);
        assert!(p(&["-n", "a", "b"]).no_dereference);
        assert!(p(&["--no-dereference", "a", "b"]).no_dereference);
        assert!(p(&["-s", "-r", "a", "b"]).relative);
        assert!(p(&["-sr", "a", "b"]).relative, "a short cluster");
        assert!(
            p(&["-rs", "a", "b"]).relative,
            "cluster order does not matter"
        );
        assert!(p(&["-T", "a", "b"]).no_target_dir);
        assert!(p(&["--no-target-directory", "a", "b"]).no_target_dir);
        assert!(p(&["-v", "a", "b"]).verbose);
        assert_eq!(
            p(&["-t", "d", "a"]).target_directory.as_deref(),
            Some(OsStr::new("d"))
        );
        assert_eq!(
            p(&["--target-directory=d", "a"])
                .target_directory
                .as_deref(),
            Some(OsStr::new("d")),
            "a long option with ="
        );
        assert_eq!(
            p(&["--target-dir", "d", "a"]).target_directory.as_deref(),
            Some(OsStr::new("d")),
            "an abbreviated long option"
        );
        assert!(
            p(&["--verb", "a", "b"]).verbose,
            "abbreviations are inferred"
        );
    }

    /// `-L`/`-P`: the last one specified wins, and neither is set without one (ln.c:56,
    /// `--help`: "the last option specified controls behavior … defaulting to -P").
    #[test]
    fn last_of_logical_and_physical_wins() {
        assert!(!p(&["al", "bl"]).logical, "the default is -P");
        assert!(p(&["-L", "al", "bl"]).logical);
        assert!(!p(&["-P", "al", "bl"]).logical);
        assert!(!p(&["-L", "-P", "al", "bl"]).logical);
        assert!(p(&["-P", "-L", "al", "bl"]).logical);
        assert!(!p(&["-P", "-L", "-P", "al", "bl"]).logical);
        assert!(
            p(&["-PL", "al", "bl"]).logical,
            "a cluster applies left to right"
        );
        assert!(
            !p(&["-L", "a", "b", "-P"]).logical,
            "an option after an operand is still read (the optstring has no '+')"
        );
    }

    /// In-scope flags combine, and `--` ends the options (G3 item 1).
    #[test]
    fn combinations_and_end_of_options() {
        let a = p(&["-snrf", "-v", "-t", "d", "x", "y"]);
        assert!(a.symbolic && a.no_dereference && a.relative && a.force && a.verbose);
        assert_eq!(a.target_directory.as_deref(), Some(OsStr::new("d")));
        let a = p(&["-s", "--", "-n", "-f"]);
        assert!(a.symbolic);
        assert!(!a.no_dereference && !a.force, "`--` ends the options");
        assert_eq!(a.files, vec![OsString::from("-n"), OsString::from("-f")]);
        assert_eq!(p(&["-sfnv", "a", "b"]).files, vec!["a", "b"]);
    }

    /// Out of scope (spec card §3): listed in `--help`, refused here, each named as the
    /// user wrote it.
    #[test]
    fn out_of_scope_flags_are_refused() {
        for (args, name) in [
            (vec!["-i", "a", "b"], "-i"),
            (vec!["--interactive", "a", "b"], "--interactive"),
            (vec!["-b", "a", "b"], "-b"),
            (vec!["--backup", "a", "b"], "--backup"),
            (vec!["--backup=numbered", "a", "b"], "--backup"),
            (vec!["-S", ".z", "a", "b"], "-S"),
            (vec!["--suffix=.z", "a", "b"], "--suffix"),
            (vec!["-d", "d", "x"], "-d"),
            (vec!["-F", "d", "x"], "-F"),
            (vec!["--directory", "d", "x"], "--directory"),
        ] {
            let e = err(&args);
            assert_eq!(
                e.message,
                format!("option '{name}' is not supported by gvnix yet"),
                "{args:?}"
            );
        }
    }

    /// `-i` in the same cluster as in-scope flags: refused, and the in-scope ones are not
    /// acted on (GNU's option loop would have run them; the pilot refuses the whole line).
    #[test]
    fn a_refused_flag_in_a_cluster_names_the_short_option() {
        assert_eq!(
            err(&["-vi", "a", "b"]).message,
            "option '-i' is not supported by gvnix yet"
        );
        assert_eq!(
            err(&["-fnb", "a", "b"]).message,
            "option '-b' is not supported by gvnix yet"
        );
    }

    /// `-r` without `-s` is a `die()` (ln.c:571-572): no "Try" line, status 1.
    #[test]
    fn relative_without_symbolic_is_fatal() {
        for args in [
            vec!["-r", "a", "b"],
            vec!["-rT", "a", "b"],
            vec!["--relative", "a"],
        ] {
            let e = post_of(&args);
            assert_eq!(e.message, "cannot do --relative without --symbolic");
            assert_eq!(e.code, Some(1));
            assert!(!e.hint, "GNU's error (EXIT_FAILURE, …) prints no usage");
        }
    }

    /// Item 3, second adjacent pair: `cannot do --relative without --symbolic`
    /// (`ln.c:571-572`) is reported although `-T` with one operand (`:580-596`) is
    /// also wrong on the same line (golden `ln-err-relative-before-T`, recorded from
    /// GNU).
    #[test]
    fn relative_without_symbolic_outranks_the_t_operand_count() {
        let e = post_of(&["-r", "-T", "a"]);
        assert_eq!(e.message, "cannot do --relative without --symbolic");
        assert_eq!(e.code, Some(1));
        assert!(!e.hint);
    }

    /// Zero operands: `missing file operand` and the usage footer, status 1 (ln.c:565-569)
    /// — carried in `Args.post`, reported by `run()` after the `-t` check, because
    /// `case 't'` (`ln.c:529-543`) precedes it (REVIEW.md round 1, item 4; goldens
    /// `ln-err-t-checked-before-operands`, `ln-err-usage-*`).
    #[test]
    fn no_operands_is_gnu_s_usage_error() {
        for args in [vec![], vec!["-s"], vec!["-T"], vec!["-r"]] {
            let e = post_of(&args);
            assert_eq!(e.message, "missing file operand", "{args:?}");
            assert_eq!(e.code, Some(1));
            assert!(e.hint);
        }
    }

    /// Item 3, first adjacent pair: `missing file operand` (`ln.c:565-569`) is reported
    /// although `-r` without `-s` (`:571-572`) is also wrong on the same line — the
    /// post-loop order is the reference's (`post_loop_checks` asks in that order).
    #[test]
    fn the_operand_check_outranks_relative_without_symbolic() {
        let e = post_of(&["-r"]);
        assert_eq!(e.message, "missing file operand");
        assert_eq!(e.code, Some(1));
        assert!(e.hint);
    }

    /// A second `-t` (`ln.c:530-531`) is carried, not returned: `run()` reports it after
    /// the first value's `stat`/`S_ISDIR`, which is where the loop reaches it (the run's
    /// own answer is pinned by `run.rs::a_second_t_follows_the_first_value_s_check` and
    /// the goldens `ln-order-t-twice-*`, `ln-order-t-first-value-before-multiple`).
    #[test]
    fn two_target_directories_are_carried() {
        for args in [
            vec!["-t", "d1", "-t", "d2", "a"],
            vec!["--target-directory=d1", "--target-dir=d2", "a"],
            vec!["-t", "d1", "-t", "d2", "--help"],
        ] {
            let a = p(&args);
            assert!(a.multiple_target_dirs, "{args:?}");
            assert_eq!(
                a.target_directory.as_deref(),
                Some(OsStr::new("d1")),
                "{args:?}"
            );
        }
        assert!(!p(&["-t", "d1", "a"]).multiple_target_dirs);
    }

    /// `-T` with `-t`, and `-T` with the wrong number of operands (ln.c:580-596). The
    /// extra operand is the third one, `file[2]`, whatever follows it.
    #[test]
    fn no_target_directory_conflicts_and_operand_counts() {
        let e = post_of(&["-T", "-t", "d", "a", "b"]);
        assert_eq!(
            e.message,
            "cannot combine --target-directory and --no-target-directory"
        );
        assert!(!e.hint);
        let e = post_of(&["-T", "a"]);
        assert_eq!(e.message, "missing destination file operand after 'a'");
        assert_eq!(e.code, Some(1));
        assert!(e.hint);
        for args in [&["-T", "a", "b", "c"][..], &["-T", "a", "b", "c", "d"][..]] {
            let e = post_of(args);
            assert_eq!(e.message, "extra operand 'c'", "{args:?}");
            assert_eq!(e.code, Some(1));
        }
    }

    /// GNU quotes an operand in these messages `shell-escape-always` (src/system.h:820-826).
    #[test]
    fn operand_counts_quote_the_operand_as_gnu_does() {
        let e = post_of(&["-T", "sp ace"]);
        assert_eq!(e.message, "missing destination file operand after 'sp ace'");
        let e = post_of(&["-T", "a", "b", "it's"]);
        assert_eq!(e.message, "extra operand \"it's\"", "a name with a quote");
        let e = post_of(&["-T", "a", "b", "l\tx"]);
        assert_eq!(e.message, "extra operand 'l'$'\\t''x'");
    }

    /// `--help`/`--version` are not errors; a `-t` that came first is kept for `run()`,
    /// which checks it before printing (ln.c:529-543, measured).
    #[test]
    fn help_and_version_win_after_the_option_loop() {
        let a = p(&["--help"]);
        assert_eq!(a.display, Some(Display::Help));
        assert_eq!(p(&["--version"]).display, Some(Display::Version));
        assert_eq!(p(&["--he"]).display, Some(Display::Help));
        assert_eq!(
            p(&["-s", "--version", "a", "b"]).display,
            Some(Display::Version)
        );
        assert_eq!(
            p(&["-t", "d", "--help"]).target_directory.as_deref(),
            Some(OsStr::new("d")),
            "a -t before --help was read in the same loop, so run() checks it first"
        );
    }

    /// A `--help`/`-T` combination keeps the operand rules of `-T`.
    #[test]
    fn two_operands_are_enough_without_no_target_dir() {
        assert_eq!(p(&["a", "b"]).files.len(), 2);
        assert_eq!(
            p(&["a"]).files.len(),
            1,
            "one operand means the current directory"
        );
        assert_eq!(p(&["a", "b", "c", "d"]).files.len(), 4);
    }

    /// `-t`'s value is the next argument whatever it starts with (REVIEW.md round 1,
    /// item 1; glibc reads `-t`'s argument as `optarg` inside its loop, `ln.c:529-543`):
    /// `-t -f`, `-t -Q`, `-t --`, `-t --bogus` and `--target-directory -x` all carry the
    /// word as the directory name, so `run()`'s `case 't'` half answers GNU's
    /// `failed to access '<word>'` (goldens `ln-err-t-value-*`, recorded from GNU).
    /// `command()` needs `allow_hyphen_values(true)` on the argument for this; without
    /// it clap refuses the value with its own text.
    #[test]
    fn t_takes_a_value_that_looks_like_an_option() {
        for (args, want) in [
            (vec!["-t", "-f"], "-f"),
            (vec!["-t", "-Q"], "-Q"),
            (vec!["-t", "--"], "--"),
            (vec!["-t", "--bogus"], "--bogus"),
            (vec!["--target-directory", "-x"], "-x"),
            (vec!["-t", "-s", "a"], "-s"),
        ] {
            let a = p(&args);
            assert_eq!(
                a.target_directory.as_deref(),
                Some(OsStr::new(want)),
                "{args:?}"
            );
        }
    }

    /// The other valued options of `ln` are checked the same way (REVIEW.md round 1,
    /// item 1): `-S` takes a hyphen value (`allow_hyphen_values` it already had);
    /// `--backup`'s value is optional and, as glibc's `optional_argument`, only ever
    /// written with `=`; no flag option takes a value.
    #[test]
    fn the_other_valued_options_match_glibc_too() {
        // `-S` is refused as out of scope, but the value is read past the hyphen first:
        // a `-S -f` line refuses `-S`, not `-f`, and `--suffix` never swallows `-f`.
        let e = err(&["-S", "-f", "a", "b"]);
        assert_eq!(e.message, "option '-S' is not supported by gvnix yet");
        // `--backup` with no `=` takes no next word: `--backup -Q` is `-Q`'s error,
        // which glibc reports as an invalid option (the core's `check_at` does).
        let e = core_parse(&["--backup", "-Q"]);
        assert!(e.is_ok(), "no value is read after `--backup`");
        let e = err(&["--backup=numbered", "a", "b"]);
        assert_eq!(e.message, "option '--backup' is not supported by gvnix yet");
    }

    /// api-0.80 (04 §2, "Value errors before a later getopt error"): what the core
    /// does for an applet with `OPTIONS_IN_ORDER` (`crates/gvnix-applet-api/src/registry.rs:217-234`).
    /// `OptTable::check_at` runs first; when it fails at argument *k*, `parse()` is called
    /// on the arguments before *k* with `options_cut = true`, an error it returns there is
    /// printed instead of getopt's message, and an `Ok` value is dropped (`ctx.rs:57`), so
    /// the core prints its own error. An argument vector the check accepts is parsed as
    /// today: no cut.
    fn core_parse(argv: &[&str]) -> Result<LnArgs, UsageError> {
        use gvnix_applet_api::getopt::OptTable;
        let cmd = command();
        let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
        let (args, cut): (Vec<OsString>, bool) = match OptTable::new(&cmd).check_at(&raw) {
            Ok(_) => (raw, false),
            Err((at, _)) => (raw[..at].to_vec(), true),
        };
        let m = cmd
            .try_get_matches_from(std::iter::once(OsString::from("ln")).chain(args.iter().cloned()))
            .expect("clap takes the arguments before the option getopt failed on");
        let c = ParseCtx {
            prog: "ln".into(),
            args,
            options_cut: cut,
            ..Default::default()
        };
        parse(&m, &c)
    }

    /// The `case 't':` check that needs no file system (`ln.c:530-531`) is in the loop,
    /// so it is reported before a getopt error at a later argument (goldens
    /// `ln-order-t-twice-*`, recorded from GNU).
    #[test]
    fn an_in_loop_t_error_wins_over_a_later_getopt_error() {
        for argv in [
            vec!["-t", "d", "-t", "d2", "-Q"],
            vec!["--target-directory=d", "--target-dir=d2", "--bogus"],
            vec!["a", "-t", "d", "-t", "d2", "-Q"],
        ] {
            let e = core_parse(&argv).expect_err("the loop's own error comes first: {argv:?}");
            assert_eq!(
                e.message, "multiple target directories specified",
                "{argv:?}"
            );
            assert_eq!(e.code, Some(1), "{argv:?}");
            assert!(
                !e.hint,
                "a `die()` inside the loop prints no usage (ln.c:531)"
            );
        }
    }

    /// A carried `case 't':` repeat belongs to the option loop (`ln.c:530-531`), and the
    /// loop ends before anything after it — including this applet's refusal of a spec card
    /// §3 flag, which GNU's own loop reads without complaint. So while a repeat is
    /// outstanding the refusals are not asked, and `run()` answers the repeat: `ln -t d
    /// -t d2 -i` is GNU's "multiple target directories specified" (golden
    /// `ln-order-t-twice-refused-flag`, recorded from GNU).
    #[test]
    fn a_carried_t_repeat_outranks_the_out_of_scope_refusals() {
        for argv in [
            vec!["-t", "d", "-t", "d2", "-i"],
            vec!["-t", "d", "-t", "d2", "-d", "a", "b"],
            vec!["-t", "nope", "-t", "d", "-S", ".z"],
        ] {
            let a = core_parse(&argv).expect("the loop's answer is carried, not refused");
            assert!(a.multiple_target_dirs, "{argv:?}");
        }
        // without a repeat the refusal stays parse()'s own (spec card §3)
        let e = err(&["-i", "a", "b"]);
        assert_eq!(e.message, "option '-i' is not supported by gvnix yet");
    }

    /// Under a cut nothing the reference checks *after* its loop may report: the operand
    /// rules (`ln.c:565-569`), `-r` without `-s` (571-572), the `-T` block (580-596), and
    /// this applet's refusal of a spec card §3 flag, which GNU's loop reads without
    /// complaint (`ln.c:497-513, 550-553`). Each of these answers `Ok`, so the core's
    /// getopt message is what prints (goldens `ln-order-*-then-getopt`).
    #[test]
    fn a_cut_reports_no_check_after_the_loop() {
        for argv in [
            vec!["-i", "-Q"],
            vec!["-S", ".z", "-Q"],
            vec!["--backup=numbered", "-Q"],
            vec!["-d", "-Q"],
            vec!["-r", "-Q"],
            vec!["-T", "a", "b", "c", "-Q"],
            vec!["-T", "-t", "d", "a", "b", "-Q"],
            vec!["-s", "-Q"],
            vec!["-P", "-L", "-Q"],
        ] {
            assert!(
                core_parse(&argv).is_ok(),
                "{argv:?} must report nothing under the cut",
            );
        }
    }

    /// The half of `case 't':` that needs the file system (`stat (optarg, &st)`,
    /// `ln.c:534-541`) is not `parse()`'s: it answers no error for a `-t` it cannot look
    /// at, and keeps what the loop stored. `run.rs:check_target_dir` is where the message
    /// comes from when there is no cut (`ln-err-t-checked-before-operands`); with one,
    /// only the core's getopt message prints (`ln-order-t-not-a-directory-under-cut`,
    /// NOTES.md, CONTRACT_REQUEST.md §4).
    #[test]
    fn a_cut_does_not_invent_a_t_error() {
        assert!(
            core_parse(&["-t", "f", "-Q"]).is_ok(),
            "no file system in parse()"
        );
        let a = core_parse(&["-t", "d", "a", "-Q"]).expect("the loop stores the value");
        assert_eq!(a.target_directory.as_deref(), Some(OsStr::new("d")));
    }

    /// `case_GETOPT_HELP_CHAR` (`ln.c:554`) prints and exits inside the loop, so a §3
    /// flag before it is never reached: `ln -i --help` prints the help and exits 0
    /// (measured; golden `ln-order-help-wins-over-a-refused-flag`).
    #[test]
    fn help_outranks_a_refused_flag() {
        assert_eq!(p(&["-i", "--help"]).display, Some(Display::Help));
        assert_eq!(p(&["-b", "--version"]).display, Some(Display::Version));
        assert_eq!(p(&["-S", ".z", "--help"]).display, Some(Display::Help));
    }

    #[test]
    fn help_lists_every_in_scope_option() {
        let h = help_text();
        for want in [
            "--symbolic",
            "--force",
            "--no-dereference",
            "--relative",
            "--target-directory",
            "--no-target-directory",
            "--verbose",
            "--logical",
            "--physical",
            "--backup",
            "--suffix",
            "--interactive",
            "--directory",
        ] {
            assert!(h.contains(want), "the help must list {want}");
        }
    }
}
