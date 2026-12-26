use gvnix_applet_api::prelude::*;

// The option table is GNU's (`long_options`, src/cp.c:117-147 of coreutils 9.4) in GNU's
// order, with GNU's help strings, and its short set is the optstring `"abdfHilLnprst:uvxPRS:TZ"`
// (cp.c:985) — no `-h`/`-V` (`cp -h` is `invalid option -- 'h'`, measured). Upstream's
// `uu_app()` (08 §1.1) is the same set with its own order and translated help; the
// deviation and its reason are recorded in `UPSTREAM.md`.
//
// The deprecated `--path` alias of `--parents` is **not** here: the pinned reference does
// not have it (`cp --p` lists only `--parents` and `--preserve`), and the core builds its
// glibc-style option checks from this table (04 §2), so the table has to match the
// reference's, not the upstream source's.

/// The option ids, as in upstream `src/uu/cp/src/cp.rs` (`mod options`). Where GNU has a
/// short and a long for one option they share an id; where GNU gives a short option no
/// long one (`-p`, `-d`, `-H`) that stays visible here.
mod options {
    pub const ARCHIVE: &str = "archive";
    pub const ATTRIBUTES_ONLY: &str = "attributes-only";
    pub const BACKUP: &str = "backup";
    /// GNU's `-b`: like `--backup`, without a value of its own (optstring `b`).
    pub const BACKUP_SHORT: &str = "backup-no-argument";
    pub const COPY_CONTENTS: &str = "copy-contents";
    pub const DEBUG: &str = "debug";
    pub const DEREFERENCE: &str = "dereference";
    pub const FORCE: &str = "force";
    pub const INTERACTIVE: &str = "interactive";
    pub const LINK: &str = "link";
    pub const NO_CLOBBER: &str = "no-clobber";
    pub const NO_DEREFERENCE: &str = "no-dereference";
    pub const NO_PRESERVE: &str = "no-preserve";
    pub const NO_TARGET_DIRECTORY: &str = "no-target-directory";
    pub const ONE_FILE_SYSTEM: &str = "one-file-system";
    pub const PARENTS: &str = "parents";
    pub const PRESERVE: &str = "preserve";
    pub const PRESERVE_DEFAULT_ATTRIBUTES: &str = "preserve-default-attributes";
    pub const RECURSIVE: &str = "recursive";
    pub const REMOVE_DESTINATION: &str = "remove-destination";
    pub const REFLINK: &str = "reflink";
    pub const STRIP_TRAILING_SLASHES: &str = "strip-trailing-slashes";
    pub const SPARSE: &str = "sparse";
    pub const SUFFIX: &str = "suffix";
    pub const SYMBOLIC_LINK: &str = "symbolic-link";
    pub const TARGET_DIRECTORY: &str = "target-directory";
    pub const UPDATE: &str = "update";
    pub const UPDATE_OLDER: &str = "update-older";
    pub const VERBOSE: &str = "verbose";
    pub const SELINUX: &str = "Z";
    pub const CONTEXT: &str = "context";
    pub const CLI_SYMBOLIC_LINKS: &str = "cli-symbolic-links";
    pub const PRESERVE_LINKS: &str = "no-dereference-preserve-links";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
    pub const SOURCES: &str = "sources";
}

/// GNU's `enum Dereference` (src/copy.h:200-204): which symbolic links the source names
/// are followed through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dereference {
    /// No `-H`, `-L`, `-P`, `-d` or `-a` was given: cp.c:1211-1218 chooses one from
    /// `-r` and `-l` before anything runs.
    Undefined,
    /// `-P`, `-d`, `-a`: never.
    Never,
    /// `-H`: only the command-line arguments.
    CommandLine,
    /// `-L`, and the default when not recursive: always.
    Always,
}

/// What decides whether an existing destination is replaced: GNU's `x.update` together with
/// `x.interactive` being `I_UNSPECIFIED`, `I_ALWAYS_NO` or `I_ALWAYS_SKIP`
/// (cp.c:1134-1157). `-i` (`I_ASK_USER`) is out of scope (spec card §3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Update {
    /// Replace every existing destination (the default, and `--update=all`).
    #[default]
    All,
    /// `-u`, `--update` with no value, `--update=older`: only if the destination is older.
    Older,
    /// `--update=none`: never, and a skipped file is not a failure.
    None,
    /// `-n`: as `None`. In the pinned reference `-n` *is* `--update=none` (the Ubuntu
    /// patch: `cp: warning: behavior of -n is non-portable and may change in future; use
    /// --update=none instead`), which is why it exits 0 and says nothing (measured).
    NoClobber,
}

/// `struct cp_options`' preservation flags (src/copy.h:190-215), set by `-a`, `-p`,
/// `--preserve=ATTRS` and `--no-preserve=ATTRS` through GNU's `decode_preserve_arg`
/// (cp.c:875-963). `require` is `x.require_preserve`: with it a failure to preserve is an
/// error, without it it is said and ignored.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Preserve {
    pub mode: bool,
    pub ownership: bool,
    pub timestamps: bool,
    pub links: bool,
    /// `--preserve=context`/`all`. There is no security context in the linkage contract
    /// (04 §4 has no such call), so an explicit `context` is refused the way GNU refuses it
    /// on a kernel without SELinux; `all` sets it as GNU does there, which is to say not at
    /// all.
    pub context: bool,
    /// `--preserve=xattr`/`all` (cp.c:942-943, 954) and `require_preserve_xattr`. With the
    /// contract's two attribute calls (api-0.90) these ask for the copy `copy_attr` does;
    /// `xattr_require` is what makes a failure fail the copy, and `-a`'s
    /// `reduce_diagnostics` (`CpArgs::archive`) is what keeps it quiet. See `run.rs`'s
    /// `copy_attr`.
    pub xattr: bool,
    pub require: bool,
    /// `require_preserve_context` (copy.h:207): `--preserve=context` asks for it, and GNU
    /// refuses on a kernel without SELinux (cp.c:1253-1256).
    pub context_require: bool,
    pub xattr_require: bool,
    /// `explicit_no_preserve_mode`: a `--no-preserve=mode` (or a `--no-preserve=all`),
    /// which makes a *new* destination take the default permissions rather than the
    /// source's masked by the umask (copy.c:3303-3310).
    pub explicit_no_mode: bool,
}

impl Preserve {
    /// `decode_preserve_arg (name, x, on_off)` for one attribute name
    /// (cp.c:917-960). `all` is the whole list, and sets `explicit_no_mode` off.
    fn apply(&mut self, name: &str, on_off: bool) {
        match name {
            "mode" => {
                self.mode = on_off;
                self.explicit_no_mode = !on_off;
            }
            "timestamps" => self.timestamps = on_off,
            "ownership" => self.ownership = on_off,
            "links" => self.links = on_off,
            "context" => {
                self.context = on_off;
                self.context_require = on_off;
            }
            "xattr" => {
                self.xattr = on_off;
                self.xattr_require = on_off;
            }
            "all" => {
                self.mode = on_off;
                self.timestamps = on_off;
                self.ownership = on_off;
                self.links = on_off;
                self.explicit_no_mode = !on_off;
                // `if (selinux_enabled)` — the pinned reference is not SELinux-enabled
                // (`cp --preserve=context` says so), so `all` leaves the context alone.
                self.xattr = on_off;
            }
            _ => {}
        }
    }
}

#[derive(Clone, Debug)]
pub struct CpArgs {
    /// `-a`: `-dR --preserve=all` with reduced diagnostics (cp.c:1012-1024).
    pub archive: bool,
    /// `-r`, `-R`, `--recursive`.
    pub recursive: bool,
    /// `-v`: report each file copied (the only flag that makes a field present).
    pub verbose: bool,
    /// `-H`, `-L`, `-P`, `-d`, `-a`, resolved as cp.c:1211-1218 does.
    pub dereference: Dereference,
    /// `-l`: hard-link the files instead of copying them.
    pub hard_link: bool,
    /// `-s`: symbolic-link them instead.
    pub symbolic_link: bool,
    /// `-u`, `-n`, `--update[=UPDATE]`.
    pub update: Update,
    /// `-n`, `--no-clobber`: how many times to say it is non-portable. The pinned
    /// reference prints the warning from the option loop, so `cp -n -n a b` prints it twice
    /// and `cp -u -n a b` still no-clobbers (measured); the long spelling counts the same
    /// way, because cp.c:1069-1071 is one `case 'n'` for both.
    pub no_clobber_warnings: usize,
    /// `--remove-destination`: unlink the destination before opening it.
    pub unlink_dest_before_opening: bool,
    /// `-f`: unlink the destination if opening it fails.
    pub unlink_dest_after_failed_open: bool,
    /// `-p`, `-a`, `--preserve`, `--no-preserve`.
    pub preserve: Preserve,
    /// `--parents`: keep the source's path under the destination directory.
    pub parents: bool,
    /// `-t DIR`: the destination directory, given as an option.
    pub target_directory: Option<OsString>,
    /// `-T`: the destination is a file, never a directory.
    pub no_target_directory: bool,
    /// The SOURCE… [DEST] operands, in order.
    pub operands: Vec<OsString>,
}

impl CpArgs {
    /// The operand that names the destination: the `-t DIRECTORY` argument, or the last
    /// operand when there are two or more (`do_copy`, cp.c:636-641 — with `-T` the last
    /// operand is a file, which is still the destination). Empty when the argument vector
    /// has no destination at all, which `parse` has already refused.
    pub fn destination_operand(&self) -> Vec<OsString> {
        match &self.target_directory {
            Some(d) => vec![d.clone()],
            None => match self.operands.last() {
                Some(d) if self.operands.len() >= 2 => vec![d.clone()],
                _ => Vec::new(),
            },
        }
    }
}

/// GNU's `long_options` (cp.c:117-147) in declaration order, with the kind of value each
/// takes (`no_argument`, `required_argument`, `optional_argument`). The core's own option
/// checks are built from `command()` (04 §2); this copy is what [`order`] reads to follow
/// GNU's "the last of `-H`, `-L`, `-P` wins" (cp.c:1035-1056).
const LONG_OPTS: &[(&str, ValueKind)] = &[
    ("archive", ValueKind::None),
    ("attributes-only", ValueKind::None),
    ("backup", ValueKind::Optional),
    ("copy-contents", ValueKind::None),
    ("debug", ValueKind::None),
    ("dereference", ValueKind::None),
    ("force", ValueKind::None),
    ("interactive", ValueKind::None),
    ("link", ValueKind::None),
    ("no-clobber", ValueKind::None),
    ("no-dereference", ValueKind::None),
    ("no-preserve", ValueKind::Required),
    ("no-target-directory", ValueKind::None),
    ("one-file-system", ValueKind::None),
    ("parents", ValueKind::None),
    ("preserve", ValueKind::Optional),
    ("recursive", ValueKind::None),
    ("remove-destination", ValueKind::None),
    ("sparse", ValueKind::Required),
    ("reflink", ValueKind::Optional),
    ("strip-trailing-slashes", ValueKind::None),
    ("suffix", ValueKind::Required),
    ("symbolic-link", ValueKind::None),
    ("target-directory", ValueKind::Required),
    ("update", ValueKind::Optional),
    ("verbose", ValueKind::None),
    ("context", ValueKind::Optional),
    ("help", ValueKind::None),
    ("version", ValueKind::None),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ValueKind {
    None,
    Required,
    Optional,
}

/// GNU's optstring, `"abdfHilLnprst:uvxPRS:TZ"` (cp.c:985): the letter and the kind of
/// value it takes. `-h` and `-V` are absent, as in the reference.
const OPTSTRING: &[(char, ValueKind)] = &[
    ('a', ValueKind::None),
    ('b', ValueKind::None),
    ('d', ValueKind::None),
    ('f', ValueKind::None),
    ('H', ValueKind::None),
    ('i', ValueKind::None),
    ('l', ValueKind::None),
    ('L', ValueKind::None),
    ('n', ValueKind::None),
    ('p', ValueKind::None),
    ('P', ValueKind::None),
    ('r', ValueKind::None),
    ('s', ValueKind::None),
    ('t', ValueKind::Required),
    ('u', ValueKind::None),
    ('v', ValueKind::None),
    ('x', ValueKind::None),
    ('R', ValueKind::None),
    ('S', ValueKind::Required),
    ('T', ValueKind::None),
    ('Z', ValueKind::None),
];

/// One of the options whose effect depends on the order they are given in: they assign to
/// the same field of GNU's `cp_options`, so the last one wins.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Spec {
    /// `-a`
    Archive,
    /// `-d`
    PreserveLinksNoDeref,
    /// `-H`
    DerefCli,
    /// `-L`
    DerefAlways,
    /// `-P`
    DerefNever,
    /// `-p`, or `--preserve` with no value
    PreserveDefault,
    /// `--preserve=ATTRS`, with its value
    Preserve(OsString),
    /// `--no-preserve=ATTRS`, with its value
    NoPreserve(OsString),
    /// `-n`
    NoClobber,
    /// `-u`, `--update` with no value
    UpdateOlder,
    /// `--update=UPDATE`, with its value
    Update(OsString),
    /// `-t DIR`, `--target-directory=D`: only its position matters (GNU's second one is
    /// an error, cp.c:1123-1125)
    TargetDir,
    /// `--sparse=WHEN`, with its value: out of scope, but the reference checks the value
    /// inside the loop (cp.c:999-1000), so a cut must answer that check
    Sparse(OsString),
    /// `--reflink[=WHEN]`, with its value when one was given (cp.c:1006-1008)
    Reflink(OsString),
}

/// The arguments of `c.args` that name an option, in the order they appear, each with its
/// value when it has one (`--preserve=mode` names the value in the token itself;
/// `--no-preserve mode` in the next one).
///
/// The core has already accepted `c.args` against `command()` the way glibc's
/// `getopt_long` would (04 §2), so this walk only has to follow the same syntax; it exists
/// because clap answers "which flags were given", not "in what order", and GNU's
/// `x.dereference`, `x.update` and the whole of `decode_preserve_arg` are assigned in
/// command-line order (cp.c:1012-1157). Measured: `cp -L -P l d` copies the link, `cp -P
/// -L l d` copies what it points at; `--preserve=all --no-preserve=mode` does not preserve
/// the mode, the other way round does.
fn order(c: &ParseCtx) -> Vec<Spec> {
    let mut out = Vec::new();
    let mut i = 0;
    let args = &c.args;
    while i < args.len() {
        let a = args[i].as_os_str().as_encoded_bytes();
        i += 1;
        if a == b"--" {
            break; // the rest are operands
        }
        if let Some(long) = a.strip_prefix(b"--") {
            let (name, inline) = match long.iter().position(|b| *b == b'=') {
                Some(k) => (
                    &long[..k],
                    Some(crate::platform::path_from_bytes(&long[k + 1..]).into_os_string()),
                ),
                None => (long, None),
            };
            // glibc's unique-prefix rule; an ambiguous or unknown name never reaches here,
            // the core has reported it already.
            let hits: Vec<&(&str, ValueKind)> = LONG_OPTS
                .iter()
                .filter(|(n, _)| n.as_bytes().starts_with(name))
                .collect();
            let (full, kind) = match hits.as_slice() {
                [x] => **x,
                _ => continue,
            };
            let mut value = None;
            if kind != ValueKind::None {
                value = inline;
                if kind == ValueKind::Required && value.is_none() {
                    // the value is the next argument, which is not an option
                    value = args.get(i).cloned();
                    i += 1;
                }
            }
            // Every name in `LONG_OPTS` has an arm here: one that replays the option, or
            // one that says where it is handled instead. An entry with neither is silently
            // ignored, which is how `--no-clobber` came to overwrite its destination
            // (round 2 review, finding 1). The guard test
            // `every_long_option_has_an_arm_in_the_replay` keeps the two in step.
            let spec = match (full, value) {
                ("archive", _) => Some(Spec::Archive),
                ("no-dereference", _) => Some(Spec::DerefNever),
                ("dereference", _) => Some(Spec::DerefAlways),
                // cp.c:1081-1092: `--preserve` with no value falls through to `-p`.
                ("preserve", None) => Some(Spec::PreserveDefault),
                ("preserve", Some(v)) => Some(Spec::Preserve(v)),
                ("no-preserve", Some(v)) => Some(Spec::NoPreserve(v)),
                // cp.c:1069-1071 is one `case 'n'` for both spellings (`--no-clobber`
                // reaches it through its `val == 'n'`), and Ubuntu's warning prints from
                // there: the long form is `Spec::NoClobber` exactly as `-n` is.
                ("no-clobber", _) => Some(Spec::NoClobber),
                // cp.c:1134-1137: `--update` with no value is `-u`.
                ("update", None) => Some(Spec::UpdateOlder),
                ("update", Some(v)) => Some(Spec::Update(v)),
                ("sparse", Some(v)) => Some(Spec::Sparse(v)),
                ("reflink", Some(v)) => Some(Spec::Reflink(v)),
                ("target-directory", _) => Some(Spec::TargetDir),
                // --- no order effect: the option sets one field of its own, and `parse`
                // reads it from `ArgMatches` where `CpArgs` is built (each id named there
                // is set by `command()`). Two of them are read after the loop because GNU
                // checks them there, and this arm only says the replay has nothing to do. ---
                ("recursive", _)
                | ("verbose", _)
                | ("link", _)
                | ("symbolic-link", _)
                | ("force", _)
                | ("remove-destination", _)
                | ("parents", _)
                | ("no-target-directory", _) => None,
                // --- out of scope (spec card §3): `parse` refuses each of these after its
                // loop with `UsageError::unsupported`; the reference's loop accepted them,
                // so with a cut (`ctx.options_cut`) only a value checked *in* that loop is
                // answered, which is why `--sparse` and `--reflink` are replayed above. ---
                ("attributes-only", _)
                | ("backup", _)
                | ("copy-contents", _)
                | ("debug", _)
                | ("interactive", _)
                | ("one-file-system", _)
                | ("strip-trailing-slashes", _)
                | ("suffix", _)
                | ("context", _) => None,
                // `--help` and `--version` are answered by the core's option layer before
                // the applet sees the arguments (04 §2), so they never reach `parse`.
                ("help", _) | ("version", _) => None,
                // A name with no arm above is a bug, not a silent skip.
                _ => None,
            };
            if let Some(s) = spec {
                out.push(s);
            }
            continue;
        }
        if a.first() != Some(&b'-') || a.len() == 1 {
            continue; // an operand; GNU's optstring has no leading `+`
        }
        for (pos, byte) in a[1..].iter().copied().enumerate() {
            let ch = char::from(byte);
            let kind = match OPTSTRING.iter().find(|(c, _)| *c == ch) {
                Some((_, k)) => *k,
                // not in the optstring: the core has already reported it
                None => break,
            };
            let spec = match ch {
                'a' => Some(Spec::Archive),
                'd' => Some(Spec::PreserveLinksNoDeref),
                't' => Some(Spec::TargetDir),
                'H' => Some(Spec::DerefCli),
                'L' => Some(Spec::DerefAlways),
                'P' => Some(Spec::DerefNever),
                'p' => Some(Spec::PreserveDefault),
                'n' => Some(Spec::NoClobber),
                'u' => Some(Spec::UpdateOlder),
                _ => None,
            };
            if let Some(s) = spec {
                out.push(s);
            }
            match kind {
                // `-t DIR`: the rest of the cluster is its value if there is one, and the
                // next argument otherwise; either way the cluster ends here.
                ValueKind::Required => {
                    if pos + 1 >= a.len() {
                        i += 1;
                    }
                    break;
                }
                // `-b` has no value in GNU's optstring; nothing else here can take one.
                ValueKind::Optional | ValueKind::None => {}
            }
        }
    }
    out
}

/// `command()`: every option GNU lists, in GNU's order, so `--help` shows the same set
/// (08 §2, spec card §3) and the core's checks match the reference's (04 §2).
pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("cp")
        .version(<crate::Cp as AppletImpl>::META.version)
        .about("Copy SOURCE to DEST, or multiple SOURCE(s) to DIRECTORY.")
        .override_usage(
            "cp [OPTION]... [-T] SOURCE DEST\n  \
             or:  cp [OPTION]... SOURCE... DIRECTORY\n  \
             or:  cp [OPTION]... -t DIRECTORY SOURCE...",
        )
        .disable_help_flag(true)
        .disable_version_flag(true)
        .args_override_self(true)
        .infer_long_args(true)
        .arg(
            Arg::new(ARCHIVE)
                .short('a')
                .long(ARCHIVE)
                .action(ArgAction::SetTrue)
                .help("same as -dR --preserve=all"),
        )
        .arg(
            Arg::new(ATTRIBUTES_ONLY)
                .long(ATTRIBUTES_ONLY)
                .action(ArgAction::SetTrue)
                .help("don't copy the file data, just the attributes"),
        )
        .arg(
            Arg::new(BACKUP)
                .long(BACKUP)
                .value_name("CONTROL")
                .num_args(0..=1)
                .require_equals(true)
                .value_parser(value_parser!(OsString))
                .help("make a backup of each existing destination file"),
        )
        .arg(
            Arg::new(INTERACTIVE)
                .short('i')
                .long(INTERACTIVE)
                .action(ArgAction::SetTrue)
                .help("prompt before overwrite"),
        )
        .arg(
            Arg::new(BACKUP_SHORT)
                .short('b')
                .action(ArgAction::SetTrue)
                .help("like --backup but does not accept an argument"),
        )
        .arg(
            Arg::new(COPY_CONTENTS)
                .long(COPY_CONTENTS)
                .action(ArgAction::SetTrue)
                .help("copy contents of special files when recursive"),
        )
        .arg(
            Arg::new(DEBUG)
                .long(DEBUG)
                .action(ArgAction::SetTrue)
                .help("explain how a file is copied.  Implies -v"),
        )
        .arg(
            Arg::new(DEREFERENCE)
                .short('L')
                .long(DEREFERENCE)
                .action(ArgAction::SetTrue)
                .help("always follow symbolic links in SOURCE"),
        )
        .arg(
            Arg::new(FORCE)
                .short('f')
                .long(FORCE)
                .action(ArgAction::SetTrue)
                .help(
                    "if an existing destination file cannot be \
                       opened, remove it and try again",
                ),
        )
        .arg(
            Arg::new(CLI_SYMBOLIC_LINKS)
                .short('H')
                .action(ArgAction::SetTrue)
                .help("follow command-line symbolic links in SOURCE"),
        )
        .arg(
            Arg::new(LINK)
                .short('l')
                .long(LINK)
                .action(ArgAction::SetTrue)
                .help("hard link files instead of copying"),
        )
        .arg(
            Arg::new(NO_CLOBBER)
                .short('n')
                .long(NO_CLOBBER)
                .action(ArgAction::SetTrue)
                .help("do not overwrite an existing file and do not fail"),
        )
        .arg(
            Arg::new(NO_DEREFERENCE)
                .short('P')
                .long(NO_DEREFERENCE)
                .action(ArgAction::SetTrue)
                .help("never follow symbolic links in SOURCE"),
        )
        .arg(
            Arg::new(NO_PRESERVE)
                .long(NO_PRESERVE)
                .value_name("ATTR_LIST")
                .num_args(1)
                .value_parser(value_parser!(OsString))
                .help("don't preserve the specified attributes"),
        )
        .arg(
            Arg::new(PRESERVE_LINKS)
                .short('d')
                .action(ArgAction::SetTrue)
                .help("same as --no-dereference --preserve=links"),
        )
        .arg(
            Arg::new(NO_TARGET_DIRECTORY)
                .short('T')
                .long(NO_TARGET_DIRECTORY)
                .action(ArgAction::SetTrue)
                .help("treat DEST as a normal file"),
        )
        .arg(
            Arg::new(ONE_FILE_SYSTEM)
                .short('x')
                .long(ONE_FILE_SYSTEM)
                .action(ArgAction::SetTrue)
                .help("stay on this file system"),
        )
        .arg(
            Arg::new(PARENTS)
                .long(PARENTS)
                .action(ArgAction::SetTrue)
                .help("use full source file name under DIRECTORY"),
        )
        .arg(
            Arg::new(PRESERVE)
                .long(PRESERVE)
                .value_name("ATTR_LIST")
                .num_args(0..=1)
                .require_equals(true)
                .value_parser(value_parser!(OsString))
                .help("preserve the specified attributes"),
        )
        .arg(
            Arg::new(PRESERVE_DEFAULT_ATTRIBUTES)
                .short('p')
                .action(ArgAction::SetTrue)
                .help("same as --preserve=mode,ownership,timestamps"),
        )
        .arg(
            // GNU's help line is `-R, -r, --recursive`: clap takes one short per `Arg`,
            // so `-r` is the alias.
            Arg::new(RECURSIVE)
                .short('R')
                .visible_short_alias('r')
                .long(RECURSIVE)
                .action(ArgAction::SetTrue)
                .help("copy directories recursively"),
        )
        .arg(
            Arg::new(REFLINK)
                .long(REFLINK)
                .value_name("WHEN")
                .num_args(0..=1)
                .require_equals(true)
                .value_parser(value_parser!(OsString))
                .help("control clone/CoW copies"),
        )
        .arg(
            Arg::new(REMOVE_DESTINATION)
                .long(REMOVE_DESTINATION)
                .action(ArgAction::SetTrue)
                .help(
                    "remove each existing destination file before \
                       attempting to open it (contrast with --force)",
                ),
        )
        .arg(
            Arg::new(SPARSE)
                .long(SPARSE)
                .value_name("WHEN")
                .num_args(1)
                .value_parser(value_parser!(OsString))
                .help("control creation of sparse files"),
        )
        .arg(
            Arg::new(STRIP_TRAILING_SLASHES)
                .long(STRIP_TRAILING_SLASHES)
                .action(ArgAction::SetTrue)
                .help("remove any trailing slashes from each SOURCE argument"),
        )
        .arg(
            Arg::new(SUFFIX)
                .short('S')
                .long(SUFFIX)
                .value_name("SUFFIX")
                .num_args(1)
                .value_parser(value_parser!(OsString))
                .help("override the usual backup suffix"),
        )
        .arg(
            Arg::new(SYMBOLIC_LINK)
                .short('s')
                .long(SYMBOLIC_LINK)
                .action(ArgAction::SetTrue)
                .help("make symbolic links instead of copying"),
        )
        .arg(
            Arg::new(TARGET_DIRECTORY)
                .short('t')
                .long(TARGET_DIRECTORY)
                .value_name("DIRECTORY")
                .num_args(1)
                .value_parser(value_parser!(OsString))
                .help("copy all SOURCE arguments into DIRECTORY"),
        )
        .arg(
            Arg::new(UPDATE)
                .long(UPDATE)
                .value_name("UPDATE")
                .num_args(0..=1)
                .require_equals(true)
                .value_parser(value_parser!(OsString))
                .help("control which existing files are updated"),
        )
        .arg(
            Arg::new(UPDATE_OLDER)
                .short('u')
                .action(ArgAction::SetTrue)
                .help("equivalent to --update=older"),
        )
        .arg(
            Arg::new(VERBOSE)
                .short('v')
                .long(VERBOSE)
                .action(ArgAction::SetTrue)
                .help("explain what is being done"),
        )
        .arg(
            Arg::new(SELINUX)
                .short('Z')
                .action(ArgAction::SetTrue)
                .help("set SELinux security context of destination file to default type"),
        )
        .arg(
            Arg::new(CONTEXT)
                .long(CONTEXT)
                .value_name("CTX")
                .num_args(0..=1)
                .require_equals(true)
                .value_parser(value_parser!(OsString))
                .help("like -Z, or set the SELinux or SMACK security context to CTX"),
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
            Arg::new(SOURCES)
                .action(ArgAction::Append)
                .num_args(1..)
                .value_parser(value_parser!(OsString)),
        )
}

/// `xargmatch` (gnulib `argmatch.c`, called by `decode_preserve_arg`, cp.c:915, and by the
/// `--update` case, cp.c:1140): an exact match, or a unique prefix, of one of `names`;
/// nothing matching is `invalid argument`, more than one is `ambiguous argument`, and both
/// print the list. The list and the quotes are GNU's; the exit is 1 with the "Try" line
/// (measured: `cp --preserve=bogus s d`).
fn xargmatch(
    opt: &str,
    value: &OsStr,
    names: &[&str],
    mut apply: impl FnMut(&str),
) -> Result<(), String> {
    let bytes = value.as_encoded_bytes();
    let hits: Vec<&str> = names
        .iter()
        .copied()
        .filter(|n| n.as_bytes().starts_with(bytes))
        .collect();
    if let [_one] = hits.as_slice() {
        // A unique hit is applied and the value is good: every name in `names` is handled
        // by `apply` (the two name lists below are GNU's `xargmatch` tables).
        apply(hits[0]);
        return Ok(());
    }
    let what = if hits.is_empty() {
        "invalid argument"
    } else {
        "ambiguous argument"
    };
    let mut msg = format!(
        "{what} {} for {}\nValid arguments are:",
        quote_name(value, QuoteStyle::Locale),
        quote_name(OsStr::new(opt), QuoteStyle::Locale)
    );
    for n in names {
        msg.push_str(&format!(
            "\n  - {}",
            quote_name(OsStr::new(n), QuoteStyle::Locale)
        ));
    }
    Err(msg)
}

const PRESERVE_NAMES: &[&str] = &[
    "mode",
    "timestamps",
    "ownership",
    "links",
    "context",
    "xattr",
    "all",
];

const UPDATE_NAMES: &[&str] = &["all", "none", "older"];

/// `sparse_type_string` (cp.c:84-86) and `reflink_type_string` (cp.c:94-96), in that
/// order: the "Valid arguments are:" list is printed in the table's order.
const SPARSE_NAMES: &[&str] = &["never", "auto", "always"];
const REFLINK_NAMES: &[&str] = &["auto", "always", "never"];

/// `decode_preserve_arg`'s comma split (cp.c:902-962): each name between commas is an
/// `xargmatch` of its own, applied in order.
fn decode_preserve(value: &OsStr, on_off: bool, p: &mut Preserve) -> Result<(), String> {
    let opt = if on_off {
        "--preserve"
    } else {
        "--no-preserve"
    };
    let bytes = value.as_encoded_bytes();
    let mut start = 0;
    loop {
        let end = bytes[start..]
            .iter()
            .position(|b| *b == b',')
            .map(|k| start + k)
            .unwrap_or(bytes.len());
        let name = crate::platform::path_from_bytes(&bytes[start..end]).into_os_string();
        xargmatch(opt, &name, PRESERVE_NAMES, |n| p.apply(n, on_off))?;
        if end == bytes.len() {
            return Ok(());
        }
        start = end + 1;
    }
}

/// The line the reference prints from *inside* its option loop for every `-n` or
/// `--no-clobber` (the patched 9.4 the container runs: the `case 'n'` at cp.c:1069-1071,
/// which both spellings reach, plus Ubuntu's text). `go()` says it before any copying; a
/// usage error found later in the same argv comes after it, so it goes in
/// [`UsageError::earlier`] (api-0.81) — the lines GNU printed before the error, which the
/// core prefixes with `cp: ` like any other diagnostic. `parse()` stays pure (04 §3:
/// validate, do not write).
pub const NO_CLOBBER_WARNING: &str = concat!(
    "warning: behavior of -n is non-portable and may change in future; ",
    "use --update=none instead",
);

/// The same error with the `-n` warnings the loop has already reached in front of it:
/// one per `-n`/`--no-clobber`, as the reference prints them. Every error `parse` reports
/// from after that option loop — a value error inside it, or any of the checks below it —
/// goes through here, because by the time the reference reaches those the loop has printed.
fn in_loop(a: &CpArgs, mut e: UsageError) -> UsageError {
    e.earlier
        .extend(std::iter::repeat_n(NO_CLOBBER_WARNING, a.no_clobber_warnings).map(str::to_owned));
    e
}

pub fn parse(m: &ArgMatches, c: &ParseCtx) -> Result<CpArgs, UsageError> {
    use options::*;
    // The checks below are split where `cp.c` splits them: the option loop (cp.c:992-1204)
    // and everything after it (cp.c:1213-1279, and `do_copy`'s argument checks at 615-641).
    // `OPTIONS_IN_ORDER` (api-0.80) makes that split visible to the user: when the core's
    // getopt check fails at an argument, `parse` is first run on the arguments before it
    // with `ctx.options_cut` set, and only an error from the loop half is printed (04 §2).

    let operands: Vec<OsString> = m
        .get_many::<OsString>(SOURCES)
        .map(|v| v.cloned().collect())
        .unwrap_or_default();

    let mut a = CpArgs {
        archive: false,
        recursive: m.get_flag(RECURSIVE),
        verbose: m.get_flag(VERBOSE),
        dereference: Dereference::Undefined, // resolved below, as cp.c:1211 does
        hard_link: m.get_flag(LINK),
        symbolic_link: m.get_flag(SYMBOLIC_LINK),
        update: Update::All,
        no_clobber_warnings: 0,
        unlink_dest_before_opening: m.get_flag(REMOVE_DESTINATION),
        unlink_dest_after_failed_open: m.get_flag(FORCE),
        preserve: Preserve::default(),
        parents: m.get_flag(PARENTS),
        target_directory: m.get_one::<OsString>(TARGET_DIRECTORY).cloned(),
        no_target_directory: m.get_flag(NO_TARGET_DIRECTORY),
        operands,
    };

    // GNU's loop, in argv order: the order-relevant options (see `order`) and every value
    // the reference checks inside that loop.
    let mut targets = 0;
    for spec in order(c) {
        match spec {
            // cp.c:1012-1024: `-a` is `-dR --preserve=all`, with reduced diagnostics.
            Spec::Archive => {
                a.archive = true;
                a.dereference = Dereference::Never;
                a.preserve.links = true;
                a.preserve.ownership = true;
                a.preserve.mode = true;
                a.preserve.timestamps = true;
                a.preserve.require = true;
                a.preserve.xattr = true;
                a.recursive = true;
            }
            // cp.c:1033-1036: `-d` is `--no-dereference --preserve=links`.
            Spec::PreserveLinksNoDeref => {
                a.preserve.links = true;
                a.dereference = Dereference::Never;
            }
            Spec::DerefCli => {
                a.dereference = Dereference::CommandLine;
            }
            Spec::DerefAlways => {
                a.dereference = Dereference::Always;
            }
            Spec::DerefNever => {
                a.dereference = Dereference::Never;
            }
            // cp.c:1094-1099 (`-p`, and `--preserve` with no value).
            Spec::PreserveDefault => {
                a.preserve.ownership = true;
                a.preserve.mode = true;
                a.preserve.timestamps = true;
                a.preserve.require = true;
            }
            // cp.c:1081-1091: `--preserve=ATTRS` also sets `require_preserve`.
            Spec::Preserve(v) => {
                match decode_preserve(&v, true, &mut a.preserve) {
                    Ok(()) => {}
                    Err(e) => return Err(in_loop(&a, UsageError::new(e))),
                }
                a.preserve.require = true;
            }
            Spec::NoPreserve(v) => match decode_preserve(&v, false, &mut a.preserve) {
                Ok(()) => {}
                Err(e) => return Err(in_loop(&a, UsageError::new(e))),
            },
            Spec::NoClobber => {
                a.update = Update::NoClobber;
                a.no_clobber_warnings += 1;
            }
            // cp.c:1134-1137 (`-u`, and `--update` with no value) only sets `x.update`;
            // the reference turns that back off at cp.c:1217-1218 when `-n` was given, so
            // a plain `-u` after `-n` leaves the no-clobber state in charge (measured:
            // `cp -n -u s d` and `cp -n --update s d` both leave an existing `d` alone).
            // The same after `--update=none`, which sets what `-n` does.
            Spec::UpdateOlder => {
                if !matches!(a.update, Update::NoClobber | Update::None) {
                    a.update = Update::Older;
                }
            }
            // cp.c:1123-1125: a second `-t` is `error (EXIT_FAILURE, 0, …)` inside the
            // loop — one line, exit 1, no "Try" line (measured).
            Spec::TargetDir => {
                targets += 1;
                if targets > 1 {
                    return Err(in_loop(
                        &a,
                        UsageError::fatal("multiple target directories specified", 1),
                    ));
                }
            }
            // Out of scope (card §3), but the reference checks the *value* in the loop
            // (cp.c:999-1000, cp.c:1006-1008), so under a cut that check is what the
            // user sees. Without a cut the flag itself is refused below.
            Spec::Sparse(v) if c.options_cut => {
                match xargmatch("--sparse", &v, SPARSE_NAMES, |_| {}) {
                    Ok(()) => {}
                    Err(e) => return Err(in_loop(&a, UsageError::new(e))),
                }
            }
            Spec::Reflink(v) if c.options_cut => {
                match xargmatch("--reflink", &v, REFLINK_NAMES, |_| {}) {
                    Ok(()) => {}
                    Err(e) => return Err(in_loop(&a, UsageError::new(e))),
                }
            }
            // Out of scope, and the reference's loop only stored a valid value: refused
            // below, after the loop (card §3).
            Spec::Sparse(_) | Spec::Reflink(_) => {}
            Spec::Update(v) => {
                // The reference (the patched 9.4 in the container, which is what prints the
                // `-n` warning) reads the value whatever `-n` did before it: `cp -n
                // --update=bogus -Q` says `invalid argument ‘bogus’ for ‘--update’` (measured).
                let mut got = Update::All;
                match xargmatch("--update", &v, UPDATE_NAMES, |n| {
                    got = match n {
                        "none" => Update::None,
                        "older" => Update::Older,
                        _ => Update::All,
                    };
                }) {
                    Ok(()) => {}
                    Err(e) => return Err(in_loop(&a, UsageError::new(e))),
                }
                // `--update` *with a value* sets the state from that value whatever an
                // earlier `-n` did (round-3 review finding 1). Measured with a source
                // newer than its destination: `cp -n --update=older s d` and `cp -n
                // --update=all s d` both write the source over `d`; only `-u` and
                // `--update` with no value (above) leave `-n` in charge, and a later `-n`
                // wins again. This direction skips nothing that the reference writes.
                a.update = got;
            }
        }
    }
    // --- everything the reference does after its loop, and our own refusals ---
    // Under a cut (`ctx.options_cut`, api-0.80) the core's getopt error at the argument
    // after these is the reference's own last line, so `parse` answers `Ok` and stops
    // (the value it returns is dropped - `crates/gvnix-applet-api/src/registry.rs:217-234`).
    if c.options_cut {
        return Ok(a);
    }

    // Everything here comes after the loop, so the `-n` warnings the loop printed while it
    // read the options stand in front of every error below: measured for `-n s/a` ("missing
    // destination file operand"), `-n`, `-n -T a b c` ("extra operand"), `-n -l -s a b`,
    // `-n -t d -T a` and `-n --preserve=context a b` (round-2 review finding 2 is the first
    // of these). `in_loop` puts them in [`UsageError::earlier`] (api-0.81).
    //
    // Spec card §3's refusals are ours, not the reference's, so they belong to the half
    // after the loop: the reference's loop accepts every one of those options.
    for (id, flag) in [
        (INTERACTIVE, "-i"),
        (BACKUP_SHORT, "-b"),
        (ATTRIBUTES_ONLY, "--attributes-only"),
        (ONE_FILE_SYSTEM, "-x"),
        (DEBUG, "--debug"),
        (COPY_CONTENTS, "--copy-contents"),
        (STRIP_TRAILING_SLASHES, "--strip-trailing-slashes"),
    ] {
        if m.get_flag(id) {
            return Err(in_loop(&a, UsageError::unsupported(flag)));
        }
    }
    for (id, flag) in [
        (BACKUP, "--backup"),
        (SUFFIX, "-S"),
        (SPARSE, "--sparse"),
        (REFLINK, "--reflink"),
    ] {
        if m.contains_id(id) {
            return Err(in_loop(&a, UsageError::unsupported(flag)));
        }
    }
    if m.contains_id(CONTEXT) {
        return Err(in_loop(&a, UsageError::unsupported("--context")));
    }
    if m.get_flag(SELINUX) {
        return Err(in_loop(&a, UsageError::unsupported("-Z")));
    }

    // cp.c:1190-1195: the two link modes are mutually exclusive. `error (0, 0, …)` then
    // `usage (EXIT_FAILURE)`: the message, the "Try" line, exit 1 (measured).
    if a.hard_link && a.symbolic_link {
        return Err(in_loop(
            &a,
            UsageError::new("cannot make both hard and symbolic links"),
        ));
    }

    // cp.c:1211-1218: with no `-H`, `-L`, `-P`, `-d` or `-a`, a recursive copy that is not
    // linking never follows a link, and anything else always does.
    if a.dereference == Dereference::Undefined {
        a.dereference = if a.recursive && !a.hard_link {
            Dereference::Never
            // "This is compatible with FreeBSD." (cp.c:1214)
        } else {
            Dereference::Always
        };
    }

    // `--preserve=context` on a kernel without SELinux: cp.c:1253-1256,
    // `error (EXIT_FAILURE, 0, …)` — no "Try" line, exit 1 (measured).
    if a.preserve.context_require {
        return Err(in_loop(
            &a,
            UsageError::fatal(
                "cannot preserve security context without an SELinux-enabled kernel",
                1,
            ),
        ));
    }

    // do_copy's argument checks (cp.c:615-641), in its order: the operand count first, then
    // `-T` against `-t`, then the extra operand. All of them are decided by argv alone, so
    // they are usage errors here rather than run-time ones; whether the last operand *is* a
    // directory needs the file system and is `run()`'s.
    let n = a.operands.len();
    if n <= usize::from(a.target_directory.is_none()) {
        let msg = if n == 1 {
            format!(
                "missing destination file operand after {}",
                quote_name(a.operands[0].as_os_str(), QuoteStyle::ShellEscapeAlways)
            )
        } else {
            "missing file operand".to_string()
        };
        // The reference's option loop has already printed its `-n` warning by the time
        // `do_copy` notices the missing operand (finding 2; goldens `cp-n-no-dest` and
        // `cp-rn-no-dest`).
        return Err(in_loop(&a, UsageError::new(msg)));
    }
    if a.no_target_directory {
        if a.target_directory.is_some() {
            return Err(in_loop(
                &a,
                UsageError::fatal(
                    "cannot combine --target-directory (-t) and --no-target-directory (-T)",
                    1,
                ),
            ));
        }
        if n > 2 {
            return Err(in_loop(
                &a,
                UsageError::new(format!(
                    "extra operand {}",
                    quote_name(a.operands[2].as_os_str(), QuoteStyle::ShellEscapeAlways)
                )),
            ));
        }
    }
    Ok(a)
}

#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "cp".into(),
        args: args.iter().map(OsString::from).collect(),
        ..Default::default()
    }
}

#[cfg(test)]
pub(crate) fn matches_for(args: &[&str]) -> ArgMatches {
    command()
        .try_get_matches_from(std::iter::once("cp").chain(args.iter().copied()))
        .unwrap_or_else(|e| panic!("clap must accept {args:?}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(args: &[&str]) -> CpArgs {
        parse(&matches_for(args), &ctx_for(args)).expect("parses")
    }

    /// The text a run would print for these arguments: `<prog>: ` and the "Try" line are the
    /// core's (`StageIo`'s usage path), so this helper adds them the same way.
    fn msg(args: &[&str]) -> String {
        match parse(&matches_for(args), &ctx_for(args)) {
            Ok(_) => panic!("{args:?} parsed, but should not"),
            Err(e) => {
                let mut m = format!("cp: {}", e.message);
                if e.hint {
                    m.push_str("\nTry 'cp --help' for more information.");
                }
                m
            }
        }
    }

    /// G3 item 1, card §3: every flag in `--help` is parsed, and the ones the card puts out
    /// of scope are *refused* rather than ignored.
    #[test]
    fn the_help_flags_are_all_known() {
        let command = crate::Cp::command();
        let mut n_flags = 0;
        for a in command.get_arguments() {
            let Some(l) = a.get_long() else { continue };
            n_flags += 1;
            let out_of_scope = [
                "archive",
                "recursive",
                "verbose",
                "dereference",
                "no-dereference",
                "link",
                "symbolic-link",
                "link-directories",
                "update",
                "remove-destination",
                "force",
                "parents",
                "target-directory",
                "no-target-directory",
                "preserve",
                "no-preserve",
                "preserve-all",
                "preserve-none",
                "no-clobber",
                // `--help` and `--version` are the core's, answered by the option layer
                // before the applet sees anything.
                "help",
                "version",
            ];
            if LONG_OPTS
                .iter()
                .any(|(n, k)| n == &l && matches!(k, ValueKind::Required))
            {
                // An option that must have a value is not testable as a bare flag: the
                // option layer refuses it before the applet sees it.
                continue;
            }
            if out_of_scope.contains(&l) {
                continue;
            }
            // Everything else on the card's out-of-scope list is refused, with a message that
            // names the option the user typed.
            let long = format!("--{l}");
            let e = parse(&matches_for(&[long.as_str(), "a", "b"]), &ctx_for(&["--x"]));
            match e {
                // The message names the option as the user typed it — its short form where
                // the reference has one (`-i`, not `--interactive`).
                Err(u) => assert!(
                    u.message.starts_with("option '")
                        && u.message.ends_with("' is not supported by gvnix yet"),
                    "--{l}: {}",
                    u.message
                ),
                other => panic!("--{l} should be refused, got {other:?}"),
            }
        }
        assert!(n_flags >= 25, "the option table is thin: {n_flags}");
    }

    /// `--preserve`/`--no-preserve` are applied in the order written (cp.c:1035-1096): the
    /// set of attributes is the result of the sequence, not of the flags present.
    #[test]
    fn preservation_is_the_order_of_the_flags() {
        let a = parsed(&["-p", "s", "d"]);
        assert!(a.preserve.mode && a.preserve.ownership && a.preserve.timestamps);
        assert!(!a.preserve.links && !a.preserve.xattr && !a.preserve.context);

        let a = parsed(&["-p", "--no-preserve=mode", "s", "d"]);
        assert!(!a.preserve.mode);
        assert!(a.preserve.ownership && a.preserve.timestamps);
        // `--no-preserve=mode` after `-p` is "explicit": the destination is created with the
        // default mode rather than the source's (copy.c's `explicit_no_mode` reading).
        assert!(a.preserve.explicit_no_mode);

        let a = parsed(&["--no-preserve=mode", "-p", "s", "d"]);
        assert!(a.preserve.mode, "-p after --no-preserve wins");

        let a = parsed(&["--preserve=all", "--no-preserve=all", "s", "d"]);
        assert!(!(a.preserve.mode || a.preserve.ownership || a.preserve.timestamps));
        assert!(!(a.preserve.links || a.preserve.xattr || a.preserve.context));

        // The long forms with an attribute list, and `--preserve` alone as `-p`.
        let a = parsed(&["--preserve=mode,timestamps", "s", "d"]);
        assert!(a.preserve.mode && a.preserve.timestamps && !a.preserve.ownership);
        let a = parsed(&["--preserve", "s", "d"]);
        assert!(a.preserve.mode && a.preserve.ownership && a.preserve.timestamps);
        // The abbreviated names are glibc's xargmatch prefixes, unique here.
        let a = parsed(&["--preserve=tim", "s", "d"]);
        assert!(a.preserve.timestamps && !a.preserve.mode);
        // `context` and `xattr` set their own "require" partners (cp.c:885-905). Asking for
        // the context on a kernel without SELinux is an error already here, with the
        // reference's words and no "Try" line (`cp-err-preserve-context` in the errors
        // suite): GNU's `decode_preserve_arg` dies during option parsing.
        let args = ["--preserve=context", "s", "d"];
        let e = parse(&matches_for(&args), &ctx_for(&args)).expect_err("no SELinux here");
        assert_eq!(
            e.message,
            "cannot preserve security context without an SELinux-enabled kernel"
        );
        assert_eq!(e.code, Some(1));
        assert!(!e.hint);
        let a = parsed(&["--preserve=xattr", "s", "d"]);
        assert!(a.preserve.xattr && a.preserve.xattr_require);
        // `--preserve=links` alone: an attribute, not the `-p` set.
        let a = parsed(&["--preserve=links", "s", "d"]);
        assert!(a.preserve.links && !a.preserve.mode);
    }

    /// `-a` is `-dR --preserve=all` (cp.c:1012-1024): never follow links, recurse, keep
    /// everything, and use the reduced diagnostics.
    #[test]
    fn archive_is_dr_preserve_all() {
        let a = parsed(&["-a", "s", "d"]);
        assert!(a.archive && a.recursive);
        assert_eq!(a.dereference, Dereference::Never);
        assert!(a.preserve.mode && a.preserve.ownership && a.preserve.timestamps);
        assert!(a.preserve.links && a.preserve.xattr);
        let b = parsed(&["--archive", "s", "d"]);
        assert_eq!(b.recursive, a.recursive);
        assert_eq!(b.dereference, a.dereference);
        // `-a` can be undone: `-a --no-dereference` … and `--no-preserve` after it.
        let a = parsed(&["-a", "--no-preserve=ownership", "s", "d"]);
        assert!(a.preserve.mode && !a.preserve.ownership);
    }

    /// The last of `-H`, `-L`, `-P` wins, and `-d`/`-a` switch to never-follow
    /// (cp.c:1211-1218). With no flag at all, a recursive copy never follows and a plain one
    /// always does.
    #[test]
    fn the_dereference_flags_are_last_write_wins() {
        for (args, want) in [
            (vec!["-L", "s", "d"], Dereference::Always),
            (vec!["-P", "s", "d"], Dereference::Never),
            (vec!["-H", "s", "d"], Dereference::CommandLine),
            (vec!["-L", "-P", "s", "d"], Dereference::Never),
            (vec!["-P", "-L", "s", "d"], Dereference::Always),
            (vec!["-d", "s", "d"], Dereference::Never),
            (vec!["-a", "-H", "s", "d"], Dereference::CommandLine),
            (vec!["-H", "-a", "s", "d"], Dereference::Never),
            (vec!["-r", "s", "d"], Dereference::Never),
            (vec!["s", "d"], Dereference::Always),
        ] {
            assert_eq!(parsed(&args).dereference, want, "{args:?}");
        }
    }

    /// `-n` is not `--update=none` in the argument vector: it is the reference's
    /// non-portable spelling, which also asks for the warning (measured, Ubuntu's 9.4).
    #[test]
    fn update_modes_and_no_clobber() {
        assert_eq!(parsed(&["-u", "s", "d"]).update, Update::Older);
        assert_eq!(parsed(&["--update", "s", "d"]).update, Update::Older);
        assert_eq!(parsed(&["--update=older", "s", "d"]).update, Update::Older);
        assert_eq!(parsed(&["--update=none", "s", "d"]).update, Update::None);
        assert_eq!(parsed(&["--update=all", "s", "d"]).update, Update::All);
        let a = parsed(&["-n", "s", "d"]);
        assert_eq!(a.update, Update::NoClobber);
        assert_eq!(a.no_clobber_warnings, 1);
        // `-n` is not one spelling of `--update=none` in this reference: it wins over `-u`
        // whichever way round they are written, and it is what prints the warning
        // (measured: `cp -n -u` and `cp -u -n` both leave a newer destination alone).
        assert_eq!(parsed(&["-n", "-u", "s", "d"]).update, Update::NoClobber);
        assert_eq!(parsed(&["-u", "-n", "s", "d"]).update, Update::NoClobber);
        assert_eq!(parsed(&["--update=none", "s", "d"]).update, Update::None);
        assert_eq!(parsed(&["--update=none", "s", "d"]).no_clobber_warnings, 0);
        assert_eq!(parsed(&["-n", "-n", "s", "d"]).no_clobber_warnings, 2);
        // The long spellings are the same option (cp.c:1069-1071 is one `case 'n'` for
        // both), so they no-clobber and warn exactly as `-n` does. Without the replay's
        // `no-clobber` arm the long form did nothing at all, and `--no-clobber s d`
        // overwrote `d` in silence (round-2 review finding 1).
        let a = parsed(&["--no-clobber", "s", "d"]);
        assert_eq!(a.update, Update::NoClobber);
        assert_eq!(a.no_clobber_warnings, 1);
        // glibc's unique prefix of the long name.
        let a = parsed(&["--no-clob", "s", "d"]);
        assert_eq!(a.update, Update::NoClobber);
        assert_eq!(a.no_clobber_warnings, 1);
        // After `-a`, and before `-u`: `-n` still wins over `-u` in either order.
        let a = parsed(&["-a", "--no-clobber", "s", "d"]);
        assert_eq!(a.update, Update::NoClobber);
        assert_eq!(a.no_clobber_warnings, 1);
        assert!(a.archive, "`-a` keeps what it set");
        let a = parsed(&["--no-clobber", "-u", "s", "d"]);
        assert_eq!(a.update, Update::NoClobber);
        assert_eq!(a.no_clobber_warnings, 1);
        // Two spellings in one argv: two warnings, as the loop prints one per case.
        assert_eq!(
            parsed(&["-n", "--no-clobber", "s", "d"]).no_clobber_warnings,
            2
        );
    }

    /// Round-3 review finding 1: a later `--update=WHEN` **with a value** cancels an
    /// earlier `-n` in the reference; `-u` and `--update` with no value do not, and a
    /// later `-n` wins again. Every row of the review's table, in its order, with the
    /// destination's content GNU wrote for it in the comment (measured in the container
    /// with `echo new > s; echo old > d; touch -d 2001-01-01 d; touch -d 2020-01-01 s;
    /// cp ARGS s d; cat d` — `new` means the destination was overwritten). The warning
    /// count is one per `-n`/`--no-clobber`, whatever follows it.
    #[test]
    fn a_later_update_with_a_value_cancels_no_clobber() {
        for (args, want, warnings) in [
            // | ARGS | GNU |
            (vec!["-n", "--update=older"], Update::Older, 1), // new
            (vec!["-n", "--update=all"], Update::All, 1),     // new
            (vec!["--no-clobber", "--update=all"], Update::All, 1), // new
            (
                vec!["-n", "--update=all", "--update=older"],
                Update::Older,
                1,
            ), // new
            (
                vec!["-n", "--update=none", "--update=older"],
                Update::Older,
                1,
            ), // new
            (vec!["-n", "--update=all", "-u"], Update::Older, 1), // new
            (vec!["--update=none", "-n", "--update=all"], Update::All, 1), // new
            (vec!["-n", "-u"], Update::NoClobber, 1),         // old
            (vec!["-n", "--update"], Update::NoClobber, 1),   // old
            (vec!["-n", "--update=all", "-n"], Update::NoClobber, 2), // old
        ] {
            let mut argv = args.clone();
            argv.extend(["s", "d"]);
            let a = parsed(&argv);
            assert_eq!(a.update, want, "{args:?}");
            assert_eq!(a.no_clobber_warnings, warnings, "{args:?}");
        }
    }

    /// Round-2 review finding 1's other half: the replay in `order()` must say something
    /// about every option in `LONG_OPTS`. An entry with no arm there is read by the core's
    /// option check, accepted, and then silently dropped — which is how `--no-clobber` came
    /// to overwrite its destination. The arms above are the record; this keeps it complete.
    #[test]
    fn every_long_option_has_an_arm_in_the_replay() {
        let src = include_str!("args.rs");
        let start = src
            .find("let spec = match (full, value)")
            .expect("the replay's match is still in order()");
        let end = src[start..]
            .find("if let Some(s) = spec")
            .map(|k| start + k)
            .expect("the replay still pushes what it matched");
        let arms = &src[start..end];
        for (name, _) in LONG_OPTS {
            assert!(
                arms.contains(&format!("(\"{name}\",")),
                "`{name}` is in LONG_OPTS but has no arm in the replay: add one that \
                 returns a Spec, or one that says where the option is handled instead \
                 (an option with neither is accepted and ignored)",
            );
        }
    }

    /// `-l` and `-s` are both "link the destination", and asking for both is an argument
    /// error the reference reports before looking at any file (cp.c:1097-1103).
    #[test]
    fn link_kinds_and_their_conflict() {
        assert!(parsed(&["-l", "s", "d"]).hard_link);
        assert!(parsed(&["-s", "s", "d"]).symbolic_link);
        assert!(parsed(&["--link", "s", "d"]).hard_link);
        assert_eq!(
            msg(&["-l", "-s", "s", "d"]),
            "cp: cannot make both hard and symbolic links\nTry 'cp --help' for more information."
        );
        assert_eq!(
            msg(&["--symbolic-link", "--link", "s", "d"]),
            "cp: cannot make both hard and symbolic links\nTry 'cp --help' for more information."
        );
    }

    /// `-t` and `-T` cannot both be asked for, and that one is a `die()`: no "Try" line
    /// follows it (cp.c:1043-1047, measured).
    #[test]
    fn target_and_no_target_are_alone() {
        assert_eq!(
            parsed(&["-t", "dir", "a"]).target_directory.as_deref(),
            Some(std::ffi::OsStr::new("dir"))
        );
        assert!(parsed(&["-T", "a", "b"]).no_target_directory);
        assert_eq!(
            msg(&["-t", "dir", "-T", "a"]),
            "cp: cannot combine --target-directory (-t) and --no-target-directory (-T)"
        );
        assert_eq!(
            msg(&["--target-directory=dir", "--no-target-directory", "a"]),
            "cp: cannot combine --target-directory (-t) and --no-target-directory (-T)"
        );
    }

    /// The operand checks, in the reference's order and with its words (cp.c:615-641).
    #[test]
    fn the_operand_errors_are_gnus() {
        assert_eq!(
            msg(&[]),
            "cp: missing file operand\nTry 'cp --help' for more information."
        );
        assert_eq!(
            msg(&["-a"]),
            "cp: missing file operand\nTry 'cp --help' for more information."
        );
        assert_eq!(
            msg(&["one"]),
            "cp: missing destination file operand after 'one'\nTry 'cp --help' for more information."
        );
        assert_eq!(
            msg(&["-T", "a", "b", "c"]),
            "cp: extra operand 'c'\nTry 'cp --help' for more information."
        );
        assert_eq!(
            msg(&["-t", "dir"]),
            "cp: missing file operand\nTry 'cp --help' for more information."
        );
        // `-T` with two operands is the file-to-file case, and `-t` with three is a target
        // directory: neither is an error here.
        assert!(parse(&matches_for(&["-T", "a", "b"]), &ctx_for(&["-T", "a", "b"])).is_ok());
        assert!(
            parse(
                &matches_for(&["-t", "d", "a", "b"]),
                &ctx_for(&["-t", "d", "a", "b"])
            )
            .is_ok()
        );
    }

    /// What the reference prints *before* the error line: the `-n`/`--no-clobber` warnings
    /// its option loop had already printed when the later check failed (api-0.81's
    /// `earlier`; the core prefixes each with `<prog>: ` like any other diagnostic).
    fn earlier(args: &[&str]) -> Vec<String> {
        parse(&matches_for(args), &ctx_for(args))
            .expect_err("these arguments must not parse")
            .earlier
    }

    /// Round-2 review finding 2: the loop's warning comes first, then the operand error.
    /// Measured for every one of these (`-rn s/a`, `-n`, `-n -T a b c`, `-n -l -s a b`).
    #[test]
    fn the_n_warning_comes_before_an_error_after_the_loop() {
        for argv in [
            vec!["-n", "s/a"],
            vec!["-rn", "s/a"],
            vec!["--no-clobber", "s/a"],
            vec!["-n"],
            vec!["-n", "-t", "dir"],
            vec!["-n", "-T", "a", "b", "c"],
            vec!["-n", "-l", "-s", "a", "b"],
            vec!["-n", "-t", "d", "-T", "a"],
            vec!["-n", "--preserve=context", "a", "b"],
            vec!["-n", "-i", "a", "b"], // our own refusal, but still after the loop
        ] {
            let e = parse(&matches_for(&argv), &ctx_for(&argv)).expect_err("a usage error");
            assert_eq!(
                e.earlier,
                vec![NO_CLOBBER_WARNING.to_string()],
                "{argv:?}: {:?} / {}",
                e.earlier,
                e.message,
            );
        }
        // `-n` twice: twice, in the order the loop reached them. Without `-n`: never.
        assert_eq!(
            earlier(&["-n", "-n", "s/a"]),
            vec![NO_CLOBBER_WARNING.to_string(); 2]
        );
        assert!(earlier(&["s/a"]).is_empty());
        assert!(earlier(&["--update=none", "s/a"]).is_empty());
    }

    /// glibc's `xargmatch` message: an unknown attribute names the value, the option, and
    /// every valid argument (measured, `cp-err-preserve-bad`).
    #[test]
    fn an_unknown_attribute_lists_the_valid_ones() {
        // The exact bytes, curly or straight, depend on the locale — glibc's `quote` uses
        // the locale's quotation marks, and the reference container runs in C, which is what
        // `cp-err-preserve-bad` in `tests/golden/errors.yaml` pins. What this test pins is
        // the shape: glibc's `xargmatch` names the value, the option, and every valid one.
        let m = msg(&["--preserve=bogus", "a", "b"]);
        assert!(
            m.contains("invalid argument") && m.contains("bogus") && m.contains("--preserve"),
            "{m}"
        );
        assert!(m.contains("Valid arguments are:"), "{m}");
        for n in [
            "mode",
            "ownership",
            "timestamps",
            "links",
            "context",
            "xattr",
            "all",
        ] {
            assert!(m.contains(n), "{m}");
        }
        let m = msg(&["--update=bogus", "a", "b"]);
        assert!(
            m.contains("invalid argument") && m.contains("bogus") && m.contains("--update"),
            "{m}"
        );
        for n in ["none", "older", "all"] {
            assert!(m.contains(n), "{m}");
        }
        assert!(msg(&["--no-preserve=bogus", "a", "b"]).contains("--no-preserve"));
        // An empty value matches every attribute, so it is *ambiguous*, not invalid — as in
        // glibc and in the reference (measured).
        assert!(
            msg(&["--preserve=", "a", "b"]).contains("ambiguous argument"),
            "{}",
            msg(&["--preserve=", "a", "b"])
        );
    }

    /// An option that takes an optional value only accepts it with `=` (glibc's rule, and
    /// the reference's: `--backup x y` treats `x` as an operand).
    #[test]
    fn optional_values_need_an_equals_sign() {
        let a = parsed(&["--update=older", "x", "y"]);
        assert!(a.operands.iter().any(|o| o == "x") && a.operands.iter().any(|o| o == "y"));
        let a = parsed(&["--update=none", "x", "y"]);
        assert_eq!(a.update, Update::None);
        // `-b` has no value of its own at all (optstring `abdfHilLnprst:uvxPRS:TZ`).
        let e = parse(&matches_for(&["-b", "x", "y"]), &ctx_for(&["-b", "x", "y"]))
            .expect_err("-b is out of scope");
        assert_eq!(e.message, "option '-b' is not supported by gvnix yet");
    }

    /// Short options cluster, and `-r` is GNU's `-R` with a visible alias — including after
    /// `--`, where a leading dash stops being an option.
    #[test]
    fn clusters_and_end_of_options() {
        let a = parsed(&["-dv", "s", "d"]);
        assert_eq!(a.dereference, Dereference::Never);
        assert!(a.verbose);
        let a = parsed(&["-rfv", "s", "d"]);
        assert!(a.recursive && a.verbose);
        let a = parsed(&["--", "-weird", "d"]);
        assert_eq!(a.operands[0], "-weird", "after -- a dash is a name");
        let a = parsed(&["-v", "--", "a", "b"]);
        assert!(a.verbose && a.operands.len() == 2);
    }

    /// `-h` and `-V` are not options of this tool — the reference says `invalid option`,
    /// measured — and the words are the core's, produced from this option table (04 §2).
    #[test]
    fn there_is_no_short_help_or_version() {
        let run = |args: &[&str]| {
            let _one_run_at_a_time = crate::TEST_RUNS.lock().unwrap_or_else(|e| e.into_inner());
            let o = gvnix_applet_api::testing::run::<crate::Cp>(args, b"");
            (
                o.code,
                String::from_utf8_lossy(&o.stderr).into_owned(),
                String::from_utf8_lossy(&o.stdout).into_owned(),
            )
        };
        let (code, err, _) = run(&["-h", "a"]);
        assert_eq!(code, 1);
        assert_eq!(
            err,
            "cp: invalid option -- 'h'\nTry 'cp --help' for more information.\n"
        );
        let (_, err, _) = run(&["-V", "a"]);
        assert_eq!(
            err,
            "cp: invalid option -- 'V'\nTry 'cp --help' for more information.\n"
        );
        // `--version` is the core's text (08 §2): GNU's version, not this applet's
        let (code, err, said) = run(&["--version"]);
        assert_eq!((code, err.as_str()), (0, ""), "{said}");
        assert!(
            said.starts_with("cp (gvnix, GNU coreutils compatible) 9.4\n"),
            "{said}"
        );
    }

    /// What the core does for an applet with `OPTIONS_IN_ORDER` (`registry.rs:217-234`):
    /// the option table runs first; when it fails at argument *k*, `parse()` is called on
    /// the arguments before *k* with `options_cut` set. This is the same call sequence,
    /// built here by hand so the split can be tested without the whole pipeline.
    fn cut_parse(argv: &[&str]) -> Result<CpArgs, UsageError> {
        use gvnix_applet_api::getopt::OptTable;
        let cmd = command();
        let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
        let (args, cut): (Vec<OsString>, bool) = match OptTable::new(&cmd).check_at(&raw) {
            Ok(_) => (raw, false),
            Err((at, _)) => (raw[..at].to_vec(), true),
        };
        let m = cmd
            .try_get_matches_from(std::iter::once(OsString::from("cp")).chain(args.iter().cloned()))
            .unwrap_or_else(|e| {
                panic!("clap must take the arguments before getopt's failure: {e}")
            });
        parse(
            &m,
            &ParseCtx {
                prog: "cp".into(),
                args,
                options_cut: cut,
                ..Default::default()
            },
        )
    }

    // --- api-0.80: `OPTIONS_IN_ORDER` (04 §2, "Value errors before a later getopt error")
    // ---
    // The core runs its glibc-style option check first (`getopt.rs:276-363`); when that
    // check fails at argument *k*, `parse()` is called again on the arguments before *k*
    // with `ctx.options_cut` set (`registry.rs:217-234`), and only an error from there
    // is shown. These two tests keep `parse`'s half-and-half split exactly where `cp.c`
    // puts it: the loop (992-1204) and everything after it (1213-1258, 615-641).
    #[test]
    fn a_value_error_before_a_getopt_error_is_the_ones_we_print() {
        // In the loop: `--preserve`/`--no-preserve` (1078, 1088 -> decode_preserve_arg,
        // XARGMATCH at 915), `--update` (1139), `--sparse` (999), `--reflink` (1007),
        // the second `-t` (1123-1125). None of them may lose to the core's message.
        for (argv, first) in [
            (vec!["--preserve=bogus", "-Q"], "invalid argument"),
            (vec!["--no-preserve=bogus", "-Q"], "invalid argument"),
            (vec!["--update=bogus", "-Q"], "invalid argument"),
            (vec!["--sparse=bogus", "-Q"], "invalid argument"),
            (vec!["--reflink=bogus", "-Q"], "invalid argument"),
            (
                vec!["-t", "d", "-t", "d2", "-Q"],
                "multiple target directories specified",
            ),
            // `-n` first: the reference's `-u` case is `else if (x.interactive !=
            // I_ALWAYS_NO)` in the pristine source (1136), but the pinned reference reads
            // the value anyway (measured, golden `cp-order-update-after-n`) — after its
            // own `-n` warning line, which the error carries in `earlier` (api-0.81).
            (
                vec!["-n", "--update=bogus", "-Q"],
                "warning: behavior of -n is non-portable",
            ),
            // A bad value after an operand too: getopt permutes, the loop still reaches it.
            (vec!["a.txt", "--update=bogus", "-Q"], "invalid argument"),
        ] {
            let e = cut_parse(&argv).expect_err("the loop's error, not the core's");
            if first.starts_with("warning: behavior of -n") {
                assert_eq!(e.earlier.len(), 1, "{argv:?}");
                assert!(e.earlier[0].starts_with(first), "{argv:?}: {:?}", e.earlier);
                assert!(
                    e.message.starts_with("invalid argument") && e.message.contains("--update"),
                    "{argv:?}: {}",
                    e.message,
                );
            } else {
                assert!(e.message.starts_with(first), "{argv:?}: {}", e.message);
                assert!(e.earlier.is_empty(), "{argv:?}: {:?}", e.earlier);
            }
            // `-t` twice dies (cp.c:1123-1125 `error (EXIT_FAILURE, …)`): no Try line.
            if first == "multiple target directories specified" {
                assert!(!e.hint, "{argv:?}");
                assert_eq!(e.code, Some(1), "{argv:?}");
            }
        }
    }

    #[test]
    fn a_cut_leaves_everything_after_the_loop_to_the_core() {
        // After the loop (1213-1214, 1255-1258) or ours (card §3): with the arguments
        // before *k* the reference's loop accepted, `parse` must answer `Ok` so the core
        // prints its own getopt message (goldens `cp-order-post-*`).
        for argv in [
            vec!["-l", "-s", "-Q"],
            vec!["--preserve=context", "-Q"],
            vec!["--sparse=never", "-Q"],
            vec!["-i", "-Q"],
            vec!["-b", "-Q"],
            vec!["--backup", "-Q"],
            vec!["-T", "a", "b", "c", "-Q"],
        ] {
            assert!(cut_parse(&argv).is_ok(), "{argv:?}");
        }
        // An empty cut: nothing was accepted before the failing option, so the applet
        // has nothing to say (the core's message stands).
        assert!(cut_parse(&["-Q", "--update=bogus"]).is_ok());
    }

    #[test]
    fn the_split_of_the_checks_is_the_one_the_code_uses() {
        // Without a cut the same bad value is the applet's own error, with the Try line
        // and exit 1 the reference gives for it (measured, `cp-err-preserve-bad`).
        let e = parse(
            &matches_for(&["--preserve=bogus", "a", "b"]),
            &ctx_for(&["--preserve=bogus", "a", "b"]),
        )
        .expect_err("still a usage error");
        assert!(e.hint && e.message.starts_with("invalid argument"));
        // A value the loop accepts is not an error there; the flag is refused after it.
        let e = parse(
            &matches_for(&["--sparse=never", "a", "b"]),
            &ctx_for(&["--sparse=never", "a", "b"]),
        )
        .expect_err("out of scope (card 3)");
        assert_eq!(e.message, "option '--sparse' is not supported by gvnix yet");
    }
}
