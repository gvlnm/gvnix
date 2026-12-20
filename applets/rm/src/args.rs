use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2): `-f/--force`, `-r/-R/--recursive`, `-d/--dir`,
// `-v/--verbose`, `--preserve-root[=all]`, `--no-preserve-root`, `--one-file-system`,
// `-i`, `-I`, `--interactive[=WHEN]`. Nothing is out of scope: the owner's decision of
// 2026-11-16 is that rm follows GNU's conventions, so the prompting family is implemented
// here and by `src/run.rs::prompt` rather than refused.
//
// `command()` is upstream's `uu_app()` (08 §1.1 approach 3) with these changes, each
// marked at the option:
//   * the option texts are GNU's (`usage()` in src/rm.c:126-176 of coreutils 9.4), not
//     `uucore::translate!`; the order is GNU's `long_opts` (src/rm.c:63-79), which the
//     core uses for glibc's ambiguity list (04 §2);
//   * `-g/--progress` and the hidden `---presume-input-tty` are dropped: neither is a GNU
//     9.4 *documented* option (`rm --help` lists no `-g`, and `-presume-input-tty` is
//     GNU's own test hook, src/rm.c:70-74), so they are not in spec card §2 and must not
//     appear in our `--help` (G11). Recorded in UPSTREAM.md. (Measured: the reference does
//     *accept* `---presume-input-tty` and sets `x.stdin_tty`; the card asks us to refuse
//     it, and the tests that would need it are ported with a real pty on stdin instead —
//     see `tests/uutils.rs` and NOTES.md);
//   * clap's automatic `-h`/`-V` are off: GNU's optstring is `"dfirvIR"` (src/rm.c:225),
//     so `rm -h` is `invalid option -- 'h'` (measured: `cargo xtask gnu-run rm -- -h`);
//   * the operands are not `.required(true)`: GNU's own message is `rm: missing operand`
//     (src/rm.c:321-327), which `parse()` produces;
//   * `--interactive` and `--preserve-root` keep any value: both are checked by `parse()`,
//     which answers as GNU does (`rm --preserve-root=bogus x` is
//     `unrecognized --preserve-root argument: 'bogus'`, src/rm.c:272-274; `--interactive=
//     bogus` is gnulib's `invalid argument 'bogus' for '--interactive'` plus the list of
//     valid ones, src/rm.c:262 and `lib/argmatch.c:141-150`), where clap's
//     `PossibleValuesParser` would print clap's own text.
//
// GNU's optstring has no leading `+`, so options are recognised after operands
// (`rm a -v` is verbose): no `trailing_var_arg`, and the positional is a plain value.

/// What clap hands back for a bare `--preserve-root` (no `=`): a value no command line
/// can carry, so that the *empty* value `--preserve-root=`, which GNU rejects
/// (`unrecognized --preserve-root argument: ''`, measured), stays distinguishable from
/// the option with no value at all, which it accepts. A NUL byte cannot appear in an
/// argument (`execve` passes NUL-terminated strings).
const PRESERVE_ROOT_BARE: &str = "\u{0}";

/// The option ids, as in upstream `src/uu/rm/src/rm.rs` (`static OPT_*`).
mod options {
    pub const DIR: &str = "dir";
    pub const INTERACTIVE: &str = "interactive";
    pub const FORCE: &str = "force";
    pub const NO_PRESERVE_ROOT: &str = "no-preserve-root";
    pub const ONE_FILE_SYSTEM: &str = "one-file-system";
    pub const PRESERVE_ROOT: &str = "preserve-root";
    pub const PROMPT_ALWAYS: &str = "prompt-always";
    pub const PROMPT_ONCE: &str = "prompt-once";
    pub const RECURSIVE: &str = "recursive";
    pub const VERBOSE: &str = "verbose";
    pub const FILES: &str = "files";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

/// What `rm` is willing to ask about (spec card §2). `enum rm_interactive`
/// (`src/remove.h:23-30`) with the `interactive_type` of `src/rm.c:54-59`: it decides
/// which prompts `prompt()` (`src/remove.c:188-324`) may pose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interactive {
    /// `-i`, `--interactive=always|yes`, and a bare `--interactive` (src/rm.c:264-265):
    /// ask about every name, links included.
    Always,
    /// the default (`rm_option_init`, src/rm.c:192), `-I`, `--interactive=once`: ask only
    /// about a write-protected name when stdin is a terminal — and, for `-I`/`once`, once
    /// for the whole command line (`prompt_once`, src/rm.c:351-364).
    Sometimes,
    /// `-f` (src/rm.c:236) or `--interactive=never|no|none` (src/rm.c:269): never ask.
    Never,
}

/// `interactive_args`/`interactive_types` (`src/rm.c:84-95`), in that order — it is the
/// order gnulib's `argmatch_valid` prints in the "Valid arguments are:" block.
const INTERACTIVE_ARGS: &[(&str, Interactive)] = &[
    ("never", Interactive::Never),
    ("no", Interactive::Never),
    ("none", Interactive::Never),
    ("once", Interactive::Sometimes),
    ("always", Interactive::Always),
    ("yes", Interactive::Always),
];

#[derive(Clone, Debug)]
pub struct RmArgs {
    /// `-f`: ignore missing operands, and never complain about them.
    pub force: bool,
    /// `-r` / `-R`: remove directories and their contents.
    pub recursive: bool,
    /// `-d`: remove empty directories.
    pub dir: bool,
    /// `-v`: report every removal (the only thing that makes a field present).
    pub verbose: bool,
    /// `--one-file-system`: do not cross into another device while recursing.
    pub one_file_system: bool,
    /// `--preserve-root` (the default) / `--no-preserve-root`: whether `/` is protected.
    pub preserve_root: bool,
    /// `--preserve-root=all`: also reject an operand that is a file-system root.
    pub preserve_all_root: bool,
    /// Which prompts may be posed (`-f`, `-i`, `-I`, `--interactive[=WHEN]`): the state of
    /// `x.interactive` after `getopt_long`'s loop, the last of those options deciding
    /// (src/rm.c:235-286).
    pub interactive: Interactive,
    /// `-I` / `--interactive=once`: ask once for the whole command line, before any work
    /// (`prompt_once`, src/rm.c:211, 250, 276, 351).
    pub prompt_once: bool,
    /// Whether this stage reads a terminal (`ParseCtx::stdin_tty`, api-0.53; GNU's
    /// `x.stdin_tty = isatty (STDIN_FILENO)`, src/rm.c:198). Without `-i`/`-I` this is
    /// what decides whether a write-protected file is asked about (src/remove.c:213-214).
    pub stdin_tty: bool,
    /// The FILE operands, in order.
    pub operands: Vec<OsString>,
}

pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("rm")
        // the version clap prints for `--version`; the core sets the same on its own copy
        // of the command (crates/gvnix-applet-api/src/registry.rs), and clap's
        // `ArgAction::Version` debug-asserts that it is present.
        .version(<crate::Rm as AppletImpl>::META.version)
        .about("Remove (unlink) the FILE(s).")
        .override_usage("rm [OPTION]... [FILE]...")
        .disable_help_flag(true)
        .disable_version_flag(true)
        // GNU accepts a repeated option (`rm -r -r f` is `-r`), as upstream's
        // `args_override_self(true)` does.
        .args_override_self(true)
        .infer_long_args(true)
        // `-f, --force` (long_opts[0], src/rm.c:64).
        .arg(
            Arg::new(FORCE)
                .short('f')
                .long(FORCE)
                .action(ArgAction::SetTrue)
                .help("ignore nonexistent files and arguments, never prompt"),
        )
        // `-i` (optstring 'i', src/rm.c:225): prompt before every removal.
        .arg(
            Arg::new(PROMPT_ALWAYS)
                .short('i')
                .action(ArgAction::SetTrue)
                .help("prompt before every removal"),
        )
        // `-I` (optstring 'I'): prompt once for the whole command line.
        .arg(
            Arg::new(PROMPT_ONCE)
                .short('I')
                .action(ArgAction::SetTrue)
                .help(
                    "prompt once before removing more than three files, or when \
                       removing recursively; less intrusive than -i, while still giving \
                       protection against most mistakes",
                ),
        )
        // `--interactive[=WHEN]` (long_opts[1], src/rm.c:65). The value is not restricted:
        // `parse()` answers with gnulib's `argmatch` (see the header).
        .arg(
            Arg::new(INTERACTIVE)
                .long(INTERACTIVE)
                .value_name("WHEN")
                .num_args(0..=1)
                .require_equals(true)
                .default_missing_value("always")
                .value_parser(value_parser!(String))
                .help(
                    "prompt according to WHEN: never, once (-I), or always (-i); \
                       without WHEN, prompt always",
                ),
        )
        // `--one-file-system` (long_opts[2], src/rm.c:67).
        .arg(
            Arg::new(ONE_FILE_SYSTEM)
                .long(ONE_FILE_SYSTEM)
                .action(ArgAction::SetTrue)
                .help(
                    "when removing a hierarchy recursively, skip any directory that is \
                       on a file system different from that of the corresponding command \
                       line argument",
                ),
        )
        // `--no-preserve-root` (long_opts[3], src/rm.c:68).
        .arg(
            Arg::new(NO_PRESERVE_ROOT)
                .long(NO_PRESERVE_ROOT)
                .action(ArgAction::SetTrue)
                .help("do not treat '/' specially"),
        )
        // `--preserve-root[=all]` (long_opts[4], src/rm.c:69): the value is optional and
        // must be attached, as glibc requires for an optional_argument. Any value is
        // accepted here so `parse()` can answer as GNU does.
        .arg(
            Arg::new(PRESERVE_ROOT)
                .long(PRESERVE_ROOT)
                .value_name("all")
                .num_args(0..=1)
                .require_equals(true)
                .default_missing_value(PRESERVE_ROOT_BARE)
                .value_parser(value_parser!(String))
                .help(
                    "do not remove '/' (default); with 'all', reject any command line \
                       argument on a separate device from its parent",
                ),
        )
        // `-r, -R, --recursive` (optstring 'r' and 'R', long_opts[7], src/rm.c:75).
        .arg(
            Arg::new(RECURSIVE)
                .short('r')
                .visible_short_alias('R')
                .long(RECURSIVE)
                .action(ArgAction::SetTrue)
                .help("remove directories and their contents recursively"),
        )
        // `-d, --dir` (long_opts[8], src/rm.c:76).
        .arg(
            Arg::new(DIR)
                .short('d')
                .long(DIR)
                .action(ArgAction::SetTrue)
                .help("remove empty directories"),
        )
        // `-v, --verbose` (long_opts[9], src/rm.c:77).
        .arg(
            Arg::new(VERBOSE)
                .short('v')
                .long(VERBOSE)
                .action(ArgAction::SetTrue)
                .help("explain what is being done"),
        )
        .arg(
            Arg::new(HELP)
                .long(HELP)
                .action(ArgAction::Help)
                .help("display this help and exit"),
        )
        .arg(
            Arg::new(VERSION)
                .long(VERSION)
                .action(ArgAction::Version)
                .help("output version information and exit"),
        )
        .arg(
            Arg::new(FILES)
                .action(ArgAction::Append)
                .num_args(1..)
                .value_parser(value_parser!(OsString))
                .value_hint(clap::ValueHint::AnyPath),
        )
}

/// `diagnose_leading_hyphen` (`src/rm.c:101-122`), the other half of what `getopt_long`'s
/// `default:` case does before `usage (EXIT_FAILURE)` (line 322-324): scan the arguments in
/// order for the first one that starts with `-`, has something after the `-`, and names an
/// existing file (`lstat (arg, &st) == 0`, relative to the process's directory), and advise
/// the `./` spelling for *that* argument — not for the option that happened to fail: with a
/// file `-foo` present, `rm -q` advises `-foo` (measured). Only the first such argument
/// (`break`).
///
/// Quoting as the source has it: `quotearg_n_style (1, shell_escape_quoting_style, arg)`
/// inside the `'…'` of the suggested command, and `quoteaf (arg)` (= shell-escape-always)
/// for the name at the end. Measured with a name holding a tab and a quote:
/// `Try 'rm ./'-a'$'\t''b'\''c'' to remove the file '-a'$'\t''b'\''c'.`
///
/// There is no `ctx.fs()` here — `usage_note` runs before the stage exists — so the
/// `lstat` is the plain one, relative to the stage's directory (`ParseCtx::cwd`, which is
/// empty for the process's own).
pub fn usage_note(args: &[OsString], ctx: &ParseCtx) -> Option<String> {
    let arg = args.iter().find(|a| {
        let b = a.as_os_str().as_encoded_bytes();
        b.first() == Some(&b'-') && b.len() > 1 && names_existing_file(ctx, a)
    })?;
    Some(format!(
        "Try '{} ./{}' to remove the file {}.\n",
        ctx.prog,
        quote_name(arg.as_os_str(), QuoteStyle::ShellEscape),
        quote_name(arg.as_os_str(), QuoteStyle::ShellEscapeAlways),
    ))
}

fn names_existing_file(ctx: &ParseCtx, arg: &OsString) -> bool {
    // `lstat (arg, &st) == 0`, src/rm.c:112 — the entry itself, a dangling symbolic link
    // included. There is no `ctx.fs()` here: `usage_note` is called from the option table
    // (crates/gvnix-applet-api/src/registry.rs:179), before a stage or a `RunCtx` exists,
    // and api-0.53 hands the applet the stage's directory as `ParseCtx::cwd` (empty means
    // the process's own) and nothing else. `Path::symlink_metadata` is the same call;
    // CONTRACT_REQUEST.md §3 asks for a policy-checked one at that point.
    ctx.cwd.join(arg.as_os_str()).symlink_metadata().is_ok()
}

/// Whether this occurrence came from the command line: clap reports a flag it never saw as
/// present with a default value source, so the index of an option has to be filtered by
/// this before it can order anything (and `contains_id` is not enough either).
fn given(m: &ArgMatches, id: &str) -> bool {
    m.value_source(id) == Some(clap::parser::ValueSource::CommandLine)
}

/// The position an option was given at, first occurrence (`None` when it is absent).
fn first_at(m: &ArgMatches, id: &str) -> Option<usize> {
    given(m, id)
        .then(|| m.indices_of(id).and_then(|mut i| i.next()))
        .flatten()
}

/// The position of the last occurrence of `id`: the option `getopt_long` reaches last wins
/// (src/rm.c:259-279).
fn last_at(m: &ArgMatches, id: &str) -> Option<usize> {
    given(m, id)
        .then(|| m.indices_of(id).and_then(|mut i| i.next_back()))
        .flatten()
}

/// One usage error found while "processing options", with the position its option was
/// given at: GNU reports these as `getopt_long` reaches them (src/rm.c:223-301), so the
/// first one on the command line wins, whatever the order `parse()` looks at them in.
fn first_usage_error(mut cands: Vec<(Option<usize>, UsageError)>) -> Option<UsageError> {
    cands.sort_by_key(|(idx, _)| idx.unwrap_or(usize::MAX));
    cands.into_iter().next().map(|(_, e)| e)
}

/// One of the four options that write `x.interactive`, `x.ignore_missing_files` and
/// `prompt_once` (`src/rm.c:235-286`). `getopt_long` applies them in command-line order
/// and, but for `--interactive=never`, each writes all three — so the state after the
/// last one is what rm uses. Measured: `-f -i f` prompts and `-i -f f` does not
/// (`test_force_prompts_order`), and `-i --interactive=never nope` still reports the
/// missing name, because `interactive_never` does not touch `ignore_missing_files`
/// (src/rm.c:268-271).
#[derive(Clone, Debug)]
enum Switch {
    /// `-f`, `--force` (src/rm.c:235-239).
    Force,
    /// `-i` (src/rm.c:241-245).
    Always,
    /// `-I` (src/rm.c:247-251).
    Once,
    /// `--interactive[=WHEN]` (src/rm.c:258-286) with the value as the user wrote it; a
    /// bare `--interactive` arrives as `always` (`if (optarg) … else i =
    /// interactive_always`, src/rm.c:261-265), which is what the option's
    /// `default_missing_value` gives.
    When(String),
}

/// The occurrences of the prompting options, with the position clap recorded for each, in
/// that order — the order `getopt_long` would walk them in.
fn switches(m: &ArgMatches) -> Vec<(usize, Switch)> {
    use options::*;
    let mut v: Vec<(usize, Switch)> = Vec::new();
    for (id, s) in [
        (FORCE, Switch::Force),
        (PROMPT_ALWAYS, Switch::Always),
        (PROMPT_ONCE, Switch::Once),
    ] {
        if given(m, id) {
            v.extend(m.indices_of(id).unwrap_or_default().map(|i| (i, s.clone())));
        }
    }
    if given(m, INTERACTIVE) {
        // One value and one index per occurrence (`num_args(0..=1)`).
        let idx = m.indices_of(INTERACTIVE).unwrap_or_default();
        let vals = m
            .get_many::<String>(INTERACTIVE)
            .map(|v| v.cloned().collect::<Vec<_>>())
            .unwrap_or_default();
        v.extend(idx.zip(vals).map(|(i, val)| (i, Switch::When(val))));
    }
    v.sort_by_key(|(i, _)| *i);
    v
}

/// gnulib `argmatch` (`lib/argmatch.c:79-119`), the matcher `applets/ls/src/args.rs`
/// uses for its own `XARGMATCH` options: an exact match, else an unambiguous prefix of one
/// table entry. Prefixes that name the same value are not ambiguous — `"n"` matches
/// `never`, `no` and `none`, and all three are `interactive_never` (`interactive_types`,
/// src/rm.c:90-95), so it is accepted, as the reference answers (measured). `Err(true)` is
/// the ambiguous answer, `Err(false)` the unknown one.
fn argmatch<T: Copy + PartialEq>(arg: &str, table: &[(&str, T)]) -> Result<T, bool> {
    if let Some((_, v)) = table.iter().find(|(n, _)| *n == arg) {
        return Ok(*v);
    }
    let mut found: Option<T> = None;
    for (n, v) in table {
        if n.starts_with(arg) {
            match found {
                None => found = Some(*v),
                Some(f) if f == *v => {}
                Some(_) => return Err(true),
            }
        }
    }
    found.ok_or(false)
}

/// `argmatch_invalid` and `argmatch_valid` (`lib/argmatch.c:141-150`, `:156-177`), which
/// is what a bad `--interactive=WHEN` prints, followed by the "Try" line of
/// `ARGMATCH_DIE = usage (EXIT_FAILURE)` (`src/rm.c:33-35`): status 1, the value and the
/// option quoted with `locale_quoting_style` (`ARGMATCH_QUOTING_STYLE`,
/// `lib/argmatch.c:43-45`), the valid names grouped by value. Measured in the reference
/// container, whose locale is `C.UTF-8` (`xtask/src/exec.rs:118`):
///
/// ```text
/// rm: invalid argument ‘bogus’ for ‘--interactive’
/// Valid arguments are:
///   - ‘never’, ‘no’, ‘none’
///   - ‘once’
///   - ‘always’, ‘yes’
/// ```
///
/// With an empty value the answer is the ambiguous form (every entry starts with the empty
/// string, and they do not all name one value) — measured too.
fn argmatch_error<T: Copy + PartialEq>(
    opt: &str,
    arg: &str,
    ambiguous: bool,
    table: &[(&str, T)],
) -> UsageError {
    let mut m = format!(
        "{} argument {} for {}\nValid arguments are:",
        if ambiguous { "ambiguous" } else { "invalid" },
        quote_arg(arg),
        quote_arg(opt)
    );
    let mut i = 0;
    while i < table.len() {
        let v = table[i].1;
        let mut names = vec![quote_arg(table[i].0)];
        let mut j = i + 1;
        while j < table.len() && table[j].1 == v {
            names.push(quote_arg(table[j].0));
            j += 1;
        }
        m.push_str(&format!("\n  - {}", names.join(", ")));
        i = j;
    }
    UsageError::new(m)
}

pub fn parse(m: &ArgMatches, c: &ParseCtx) -> Result<RmArgs, UsageError> {
    use options::*;
    let operands: Vec<OsString> = m
        .get_many::<OsString>(FILES)
        .map(|v| v.cloned().collect())
        .unwrap_or_default();

    // Every candidate carries the position of the option that produced it; the earliest
    // wins, as `getopt_long` reaches it.
    let mut cands: Vec<(Option<usize>, UsageError)> = Vec::new();

    // The state `rm_option_init` starts from (src/rm.c:188-204), then the option loop
    // (src/rm.c:227-326) over the four options that share these three variables.
    let mut interactive = Interactive::Sometimes;
    let mut force = false; // x.ignore_missing_files
    let mut prompt_once = false;
    for (idx, s) in switches(m) {
        match s {
            Switch::Force => {
                interactive = Interactive::Never;
                force = true;
                prompt_once = false;
            }
            Switch::Always => {
                interactive = Interactive::Always;
                force = false;
                prompt_once = false;
            }
            Switch::Once => {
                interactive = Interactive::Sometimes;
                force = false;
                prompt_once = true;
            }
            Switch::When(v) => match argmatch(&v, INTERACTIVE_ARGS) {
                Err(amb) => cands.push((
                    Some(idx),
                    argmatch_error("--interactive", &v, amb, INTERACTIVE_ARGS),
                )),
                // src/rm.c:266-284. `interactive_never` leaves `ignore_missing_files`
                // alone; the other two clear it.
                Ok(Interactive::Never) => {
                    interactive = Interactive::Never;
                    prompt_once = false;
                }
                Ok(Interactive::Sometimes) => {
                    interactive = Interactive::Sometimes;
                    force = false;
                    prompt_once = true;
                }
                Ok(Interactive::Always) => {
                    interactive = Interactive::Always;
                    force = false;
                    prompt_once = false;
                }
            },
        }
    }

    // src/rm.c:259-263: an abbreviation of `--no-preserve-root` is refused by name —
    // `error (EXIT_FAILURE, 0, …)`, so status 1 and no "Try …" line (measured).
    if m.get_flag(NO_PRESERVE_ROOT) && !c.args.iter().any(|a| a == "--no-preserve-root") {
        cands.push((
            first_at(m, NO_PRESERVE_ROOT),
            UsageError::fatal("you may not abbreviate the --no-preserve-root option", 1),
        ));
    }

    // src/rm.c:266-276: `--preserve-root` takes the single value `all`.
    if let Some(v) = m.get_one::<String>(PRESERVE_ROOT)
        && v != "all"
        && v != PRESERVE_ROOT_BARE
    {
        // `unrecognized --preserve-root argument: %s` with `quoteaf` (single quotes).
        cands.push((
            first_at(m, PRESERVE_ROOT),
            UsageError::fatal(
                format!(
                    "unrecognized --preserve-root argument: {}",
                    quote_name(OsStr::new(v), QuoteStyle::ShellEscapeAlways)
                ),
                1,
            ),
        ));
    }

    if let Some(e) = first_usage_error(cands) {
        return Err(e);
    }

    // `--preserve-root` and `--no-preserve-root` cancel each other in the order glibc
    // reaches them (src/rm.c:259-279): the last one given decides.
    let preserve_root = match (last_at(m, PRESERVE_ROOT), last_at(m, NO_PRESERVE_ROOT)) {
        (None, None) | (Some(_), None) => true,
        (None, Some(_)) => false,
        (Some(p), Some(n)) => p > n,
    };
    let preserve_all_root = m
        .get_many::<String>(PRESERVE_ROOT)
        .is_some_and(|mut v| v.any(|s| s == "all"));

    if operands.is_empty() {
        // src/rm.c:328-337: if `x.ignore_missing_files` is set there is nothing to do and
        // the status is 0; without it, `missing operand` and the usage line. That is the
        // state after the option loop, so `-i -f` is silent and `-f -i` is not (measured).
        if force {
            return Ok(RmArgs {
                force,
                recursive: m.get_flag(RECURSIVE),
                dir: m.get_flag(DIR),
                verbose: m.get_flag(VERBOSE),
                one_file_system: m.get_flag(ONE_FILE_SYSTEM),
                preserve_root,
                preserve_all_root,
                interactive,
                prompt_once,
                stdin_tty: c.stdin_tty,
                operands,
            });
        }
        return Err(UsageError::new("missing operand"));
    }

    Ok(RmArgs {
        force,
        recursive: m.get_flag(RECURSIVE),
        dir: m.get_flag(DIR),
        verbose: m.get_flag(VERBOSE),
        one_file_system: m.get_flag(ONE_FILE_SYSTEM),
        preserve_root,
        preserve_all_root,
        interactive,
        prompt_once,
        stdin_tty: c.stdin_tty,
        operands,
    })
}

#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "rm".into(),
        args: args.iter().map(OsString::from).collect(),
        ..Default::default()
    }
}

/// A [`ParseCtx`] whose stage directory is `cwd`, as the dispatcher builds one
/// (`crates/gvnix-applet-api/src/registry.rs:288`).
#[cfg(test)]
pub(crate) fn ctx_in(args: &[&str], cwd: impl AsRef<std::path::Path>) -> ParseCtx {
    ParseCtx {
        cwd: cwd.as_ref().to_path_buf(),
        ..ctx_for(args)
    }
}

#[cfg(test)]
pub(crate) fn matches_for(args: &[&str]) -> ArgMatches {
    let mut argv: Vec<OsString> = vec![OsString::from("rm")];
    argv.extend(args.iter().map(OsString::from));
    command()
        .try_get_matches_from(argv)
        .unwrap_or_else(|e| panic!("clap must accept {args:?}: {e}"))
}

/// `parse()` for a test: the arguments as both clap's matches and `ParseCtx::args`.
#[cfg(test)]
pub(crate) fn p(args: &[&str]) -> RmArgs {
    parse(&matches_for(args), &ctx_for(args)).expect("parse")
}

/// `parse()`'s error for a test.
#[cfg(test)]
pub(crate) fn err(args: &[&str]) -> UsageError {
    parse(&matches_for(args), &ctx_for(args)).expect_err("usage error")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// G3 item 1: every in-scope flag alone, in a cluster, long, abbreviated.
    #[test]
    fn the_in_scope_flags() {
        let a = p(&["f"]);
        assert!(
            !(a.force || a.recursive || a.dir || a.verbose || a.one_file_system),
            "the defaults"
        );
        assert!(a.preserve_root, "--preserve-root is the default");
        assert!(!a.preserve_all_root);
        assert_eq!(a.operands, [OsString::from("f")]);

        assert!(p(&["-f", "f"]).force);
        assert!(p(&["--force", "f"]).force);
        assert!(p(&["--fo", "f"]).force, "long option abbreviation");
        assert!(p(&["-r", "d"]).recursive);
        assert!(p(&["-R", "d"]).recursive, "-R is GNU's other spelling");
        assert!(p(&["--recursive", "d"]).recursive);
        assert!(p(&["--rec", "d"]).recursive);
        assert!(p(&["-d", "d"]).dir);
        assert!(p(&["--dir", "d"]).dir);
        assert!(p(&["-v", "f"]).verbose);
        assert!(p(&["--verbose", "f"]).verbose);
        assert!(p(&["--one-file-system", "d"]).one_file_system);
        assert!(p(&["--one", "d"]).one_file_system);
        assert!(!p(&["--no-preserve-root", "/"]).preserve_root);
        assert!(p(&["--preserve-root=all", "d"]).preserve_all_root);
        assert!(
            p(&["--preserve-root", "d"]).preserve_root,
            "--preserve-root without a value"
        );
        assert!(
            !p(&["--preserve-root", "d"]).preserve_all_root,
            "a bare --preserve-root is not =all"
        );
    }

    #[test]
    fn combined_short_flags_and_repetition() {
        let a = p(&["-rf", "d"]);
        assert!(a.recursive && a.force);
        let a = p(&["-fr", "d"]);
        assert!(a.recursive && a.force);
        let a = p(&["-rvv", "d"]);
        assert!(a.recursive && a.verbose);
        let a = p(&["-r", "-r", "d"]);
        assert!(a.recursive, "a repeated option is still one flag");
        let a = p(&["-rR", "d"]);
        assert!(a.recursive, "-r and -R are the same flag");
        // GNU has no optstring `+`: options after an operand are still options.
        let a = p(&["f", "-v"]);
        assert!(a.verbose);
        assert_eq!(a.operands, [OsString::from("f")]);
    }

    #[test]
    fn the_end_of_options_and_operand_spelling() {
        let a = p(&["--", "-f"]);
        assert!(!a.force);
        assert_eq!(a.operands, [OsString::from("-f")]);
        let a = p(&["a", "--", "-x", "-"]);
        assert_eq!(
            a.operands,
            [
                OsString::from("a"),
                OsString::from("-x"),
                OsString::from("-"),
            ],
            "`-` is a file name for rm, not the stage input"
        );
        // `--preserve-root` has an optional argument, which glibc only takes attached:
        // `x` is an operand (measured: `rm --preserve x` reports `cannot remove 'x'`).
        let a = p(&["--preserve-root", "x"]);
        assert_eq!(a.operands, [OsString::from("x")]);
        let a = p(&["--preserve-root=all", "x"]);
        assert!(a.preserve_all_root);
        assert_eq!(a.operands, [OsString::from("x")]);
    }

    /// `--no-preserve-root` and `--preserve-root` in either order: the last wins, as
    /// glibc reaches them (src/rm.c:259-279).
    #[test]
    fn preserve_root_is_the_last_one_given() {
        assert!(!p(&["--no-preserve-root", "/"]).preserve_root);
        assert!(p(&["--no-preserve-root", "--preserve-root", "/"]).preserve_root);
        assert!(
            !p(&["--preserve-root", "--no-preserve-root", "/"]).preserve_root,
            "and --preserve-root=all keeps its effect"
        );
        assert!(
            p(&["--preserve-root=all", "--no-preserve-root", "/"]).preserve_all_root,
            "preserve_all_root is not reset by --no-preserve-root (src/rm.c:196-197, 303: `--preserve-root=all` sets `preserve_all_root`, `--no-preserve-root` only clears `root_dev_ino`)"
        );
    }

    #[test]
    fn no_operand_is_gnus_missing_operand() {
        for args in [
            &[][..],
            &["-r"][..],
            &["--preserve-root"][..],
            &["--"][..],
            &["-rv"][..],
        ] {
            let e = err(args);
            assert_eq!(e.message, "missing operand", "{args:?}");
            assert!(e.hint, "GNU adds the Try line");
            assert_eq!(e.code, None, "rm's usage exit is its USAGE_EXIT (1)");
        }
    }

    /// src/rm.c:321-324: `rm -f` with no operand is not an error at all.
    #[test]
    fn force_without_an_operand_is_not_an_error() {
        for args in [
            &["-f"][..],
            &["--force"][..],
            &["-rf"][..],
            &["-f", "--"][..],
        ] {
            let a = p(args);
            assert!(a.operands.is_empty(), "{args:?}");
            assert!(a.force);
        }
    }

    /// Card §2 and §7 pitfall 7: `-f`, `-i`, `-I` and `--interactive[=WHEN]` are one
    /// state machine (`src/rm.c:235-286`) — the last of them writes `interactive`,
    /// `ignore_missing_files` and `prompt_once`, so the order decides (measured with
    /// `target/scratch/pq.sh`, and pinned upstream by `test_force_prompts_order`).
    #[test]
    fn the_prompting_state_is_the_last_option_given() {
        let a = p(&["-i", "f"]);
        assert_eq!(a.interactive, Interactive::Always);
        assert!(
            !(a.force || a.prompt_once),
            "-i clears -f (src/rm.c:241-245)"
        );
        let a = p(&["-I", "f"]);
        assert_eq!(a.interactive, Interactive::Sometimes);
        assert!(a.prompt_once, "-I asks once for the whole command line");
        assert!(!a.force, "-I clears -f too (src/rm.c:247-251)");
        let a = p(&["-f", "f"]);
        assert_eq!(a.interactive, Interactive::Never);
        assert!(a.force && !a.prompt_once);

        for (args, want) in [
            (vec!["-f", "-i", "f"], Interactive::Always),
            (vec!["-i", "-f", "f"], Interactive::Never),
            (vec!["-i", "-I", "f"], Interactive::Sometimes),
            (vec!["-I", "-i", "f"], Interactive::Always),
            (vec!["-I", "--interactive=never", "f"], Interactive::Never),
            (vec!["--interactive=once", "-i", "f"], Interactive::Always),
            (vec!["-i", "--interactive=never", "f"], Interactive::Never),
            (vec!["-rf", "-i", "f"], Interactive::Always),
            (vec!["-f", "-I", "f"], Interactive::Sometimes),
        ] {
            let a = p(&args);
            assert_eq!(a.interactive, want, "{args:?}");
        }

        // `ignore_missing_files`: `-i`, `-I`, and `--interactive=once|always` clear it;
        // `--interactive=never` leaves it alone (src/rm.c:268-271) — measured as
        // `-f --interactive=never nope` being silent and `-i --interactive=never nope`
        // reporting the missing name.
        assert!(!p(&["-f", "-i", "f"]).force);
        assert!(!p(&["-f", "-I", "f"]).force);
        assert!(!p(&["-f", "--interactive=once", "f"]).force);
        assert!(p(&["-f", "--interactive=never", "f"]).force);
        assert!(!p(&["-i", "--interactive=never", "f"]).force);

        // `prompt_once` is written by every one of the four as well.
        assert!(p(&["--interactive=once", "a", "b", "c", "d"]).prompt_once);
        assert!(p(&["-i", "--interactive=once", "f"]).prompt_once);
        assert!(!p(&["--interactive=once", "-f", "f"]).prompt_once);
        assert!(!p(&["--interactive=once", "-i", "f"]).prompt_once);
        assert!(!p(&["--interactive=once", "--interactive=never", "f"]).prompt_once);
        assert!(!p(&["--interactive=once", "--interactive=always", "f"]).prompt_once);

        // src/rm.c:328-331 tests `x.ignore_missing_files`, which is the state after the
        // loop: `-i -f` with no operand is not an error, `-f -i` is (measured).
        let a = p(&["-i", "-f"]);
        assert!(a.operands.is_empty() && a.force);
        assert_eq!(err(&["-f", "-i"]).message, "missing operand");

        // `stdin_tty` is the stage's, from `ParseCtx` (api-0.53; GNU's
        // `x.stdin_tty = isatty (STDIN_FILENO)`, src/rm.c:198).
        let mut c = ctx_for(&["f"]);
        c.stdin_tty = true;
        assert!(parse(&matches_for(&["f"]), &c).expect("parse").stdin_tty);
        assert!(!p(&["f"]).stdin_tty, "a pipe is not a terminal");
    }

    /// `--interactive[=WHEN]` is gnulib's `argmatch` (`src/rm.c:84-96`, `:258-286`): the
    /// six names of `interactive_args`, any unambiguous prefix, and prefixes that all name
    /// one value are *not* ambiguous (`n` → never/no/none, one value). A bare
    /// `--interactive` is `always` (src/rm.c:264-265). The errors are
    /// `argmatch_invalid` + `argmatch_valid` and then `usage (EXIT_FAILURE)`
    /// (`ARGMATCH_DIE`, src/rm.c:33-35) — measured in the reference container.
    #[test]
    fn interactive_when_is_gnus_argmatch() {
        for (v, want) in [
            ("never", Interactive::Never),
            ("no", Interactive::Never),
            ("none", Interactive::Never),
            ("n", Interactive::Never),
            ("ne", Interactive::Never),
            ("once", Interactive::Sometimes),
            ("o", Interactive::Sometimes),
            ("always", Interactive::Always),
            ("alw", Interactive::Always),
            ("a", Interactive::Always),
            ("yes", Interactive::Always),
            ("y", Interactive::Always),
            ("ye", Interactive::Always),
        ] {
            let flag = format!("--interactive={v}");
            let a = p(&[&flag[..], "f"]);
            assert_eq!(a.interactive, want, "{flag}");
        }
        assert_eq!(
            p(&["--interactive", "f"]).interactive,
            Interactive::Always,
            "a bare --interactive is always"
        );
        assert_eq!(
            p(&["--int", "f"]).interactive,
            Interactive::Always,
            "an abbreviated long option, as `--int` is only `--interactive`"
        );
        assert_eq!(
            p(&["-i", "--interactive=never", "f"]).interactive,
            Interactive::Never,
            "the last occurrence wins"
        );

        let valid = "\nValid arguments are:\n  - \u{2018}never\u{2019}, \u{2018}no\u{2019}, \u{2018}none\u{2019}\n  - \u{2018}once\u{2019}\n  - \u{2018}always\u{2019}, \u{2018}yes\u{2019}";
        let e = err(&["--interactive=bogus", "f"]);
        assert_eq!(
            e.message,
            format!(
                "invalid argument \u{2018}bogus\u{2019} for \u{2018}--interactive\u{2019}{valid}"
            ),
        );
        assert!(e.hint, "ARGMATCH_DIE is `usage (EXIT_FAILURE)`");
        assert_eq!(e.code, None, "which is rm's status 1 (measured)");
        let e = err(&["--interactive=", "f"]);
        assert_eq!(
            e.message,
            format!("ambiguous argument \u{2018}\u{2019} for \u{2018}--interactive\u{2019}{valid}"),
            "the empty value prefixes every entry and they are not one value"
        );
        // `nope` is a prefix of nothing (`none` differs at the third letter).
        let e = err(&["--interactive=nope", "f"]);
        assert!(
            e.message
                .starts_with("invalid argument \u{2018}nope\u{2019}"),
            "{e}"
        );
    }

    #[test]
    fn no_preserve_root_may_not_be_abbreviated() {
        // src/rm.c:259-263; `error (EXIT_FAILURE, 0, …)` gives no "Try …" line.
        for args in [
            vec!["--no-preserve", "/"],
            vec!["--no-p", "/"],
            vec!["--no", "/"],
            vec!["-r", "--no-pre", "/"],
        ] {
            let e = err(&args);
            assert_eq!(
                e.message, "you may not abbreviate the --no-preserve-root option",
                "{args:?}"
            );
            assert!(!e.hint, "{args:?}");
            assert_eq!(e.code, Some(1), "{args:?}");
        }
        // written out in full, it is accepted.
        assert!(!p(&["--no-preserve-root", "/"]).preserve_root);
        // An abbreviation of the *other* option does not change that: `--preserve` is
        // `--preserve-root`, whose spelling GNU does not check (src/rm.c:266-279).
        let a = p(&["--no-preserve-root", "--preserve", "/"]);
        assert!(
            a.preserve_root,
            "--preserve-root comes last, so / is protected"
        );
    }

    #[test]
    fn preserve_root_takes_only_all() {
        // src/rm.c:266-276: `unrecognized --preserve-root argument: %s`, quoted by GNU's
        // `quoteaf`, status 1, no Try line.
        // `quoteaf` is shell-escape-always: single quotes even around an ordinary word.
        for (v, want) in [
            ("bogus", "'bogus'"),
            ("", "''"),
            ("ALL", "'ALL'"),
            ("al", "'al'"),
            ("a b", "'a b'"),
            ("a'b", "\"a'b\""),
        ] {
            let flag = format!("--preserve-root={v}");
            let e = err(&[&flag[..], "x"]);
            assert_eq!(
                e.message,
                format!("unrecognized --preserve-root argument: {want}"),
                "{v:?}"
            );
            assert!(!e.hint);
            assert_eq!(e.code, Some(1));
        }
    }

    /// Option errors are reported in command-line order, as `getopt_long` reaches them.
    #[test]
    fn option_errors_come_in_getopt_order() {
        let e = err(&["--interactive=bog", "--no-preserve", "x"]);
        assert!(
            e.message.starts_with("invalid argument"),
            "the argmatch error comes first: {e}"
        );
        let e = err(&["--no-preserve", "--interactive=bog", "x"]);
        assert_eq!(
            e.message,
            "you may not abbreviate the --no-preserve-root option"
        );
        let e = err(&[
            "--preserve-root=x",
            "--no-preserve-root",
            "--interactive=bog",
            "f",
        ]);
        assert_eq!(
            e.message, "unrecognized --preserve-root argument: 'x'",
            "the value error comes first"
        );
        let e = err(&["--interactive=never", "--preserve-root=x", "f"]);
        assert_eq!(
            e.message, "unrecognized --preserve-root argument: 'x'",
            "--interactive=never is not an error at all"
        );
    }

    /// The options `--help` lists (G11): every in-scope one, plus the refused ones.
    #[test]
    fn help_lists_every_option() {
        let h = command().render_help().to_string();
        for want in [
            "-f, --force",
            "-i",
            "-I",
            "--interactive",
            "--one-file-system",
            "--no-preserve-root",
            "--preserve-root",
            "-r, --recursive",
            "-R",
            "-d, --dir",
            "-v, --verbose",
            "--help",
            "--version",
        ] {
            assert!(h.contains(want), "help must show {want:?}:\n{h}");
        }
        // GNU 9.4 has no `-g`; upstream's `--progress` must not appear.
        assert!(!h.contains("--progress"), "not a GNU option:\n{h}");
    }

    /// The leading-hyphen advice (`diagnose_leading_hyphen`, src/rm.c:101-122), measured
    /// against the reference: the text, the first argument only, the `lstat` of the
    /// *argument* rather than of the option letter that failed, and both quoting styles.
    #[test]
    fn a_leading_hyphen_that_names_a_file_is_advised() {
        let d = crate::run::tests::dir("usage-note");
        std::fs::write(d.join("-x"), b"1").expect("-x");
        assert_eq!(
            usage_note(&[OsString::from("-x")], &ctx_in(&["-x"], &d)),
            Some("Try 'rm ./-x' to remove the file '-x'.\n".to_string()),
            "measured: rm -x with a file -x present"
        );
        // The option letter that failed is not the one named: `rm -q` with a file `-foo`
        // present advises `-foo` (measured), because the scan looks at every argument.
        std::fs::write(d.join("-foo"), b"1").expect("-foo");
        assert_eq!(
            usage_note(&[OsString::from("-q")], &ctx_in(&["-q"], &d)),
            None,
            "only the arguments themselves are looked at"
        );
        assert_eq!(
            usage_note(
                &[OsString::from("-q"), OsString::from("-foo")],
                &ctx_in(&[], &d)
            )
            .as_deref(),
            Some("Try 'rm ./-foo' to remove the file '-foo'.\n"),
            "the first argument that names a file"
        );
        // `-` alone is not an option-looking name (`arg[1]` must exist).
        assert_eq!(
            usage_note(&[OsString::from("-")], &ctx_in(&["-"], &d)),
            None
        );
        // A name that is not there gets nothing (`test_dash_hint_absent_without_matching_file`).
        assert_eq!(
            usage_note(&[OsString::from("-nothing")], &ctx_in(&["-nothing"], &d)),
            None
        );
        // A symbolic link counts: the reference `lstat`s, it does not `stat`.
        std::os::unix::fs::symlink("-x", d.join("-link")).expect("link");
        assert!(usage_note(&[OsString::from("-link")], &ctx_in(&["-link"], &d)).is_some());
        // The quoting of an awkward name, measured with the reference on `-a<TAB>b'c`:
        // the suggested `./` name in shell-escape, the file name in `quoteaf`.
        std::fs::write(d.join("-a\tb'c"), b"1").expect("odd name");
        assert_eq!(
            usage_note(&[OsString::from("-a\tb'c")], &ctx_in(&["-a\tb'c"], &d)),
            Some(
                "Try 'rm ./'-a'$'\\t''b'\\''c'' to remove the file '-a'$'\\t''b'\\''c'.\n"
                    .to_string()
            )
        );
    }
}
