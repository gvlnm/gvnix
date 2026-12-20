use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2). The option table is GNU's (`long_options`, src/install.c
// of coreutils 9.4) with GNU's help strings, in GNU's order; upstream's `uu_app()` (08 §1.1)
// is the same set with its own order and translated help — the deviation is recorded in
// `UPSTREAM.md`. `-c` is GNU's "(ignored)" flag and stays visible here; `-Z`, `--context`
// and `--preserve-context` are out of scope (spec card §3): they are listed in `command()`
// so `--help` shows GNU's text, and `parse()` refuses them with `install: SELinux is not
// supported`, exit 1.
//
// clap's automatic `-h`/`-V` are off: GNU's table has no `-h` short option (`install -h`
// is `invalid option -- 'h'`, measured: `cargo xtask gnu-run install -- -h`).

/// The option ids, as in upstream `src/uu/install/src/install.rs`. Where GNU has a short
/// and a long for one option they share an id; `-b` (no argument of its own) is a second
/// id, as `cp`'s `BACKUP_SHORT` is for `cp`'s `-b`.
mod options {
    pub const BACKUP: &str = "backup";
    /// GNU's `-b`: like `--backup`, without a value of its own.
    pub const BACKUP_SHORT: &str = "backup-no-argument";
    pub const COMPARE: &str = "compare";
    pub const DEBUG: &str = "debug";
    pub const DIRECTORY: &str = "directory";
    pub const IGNORED: &str = "ignored";
    pub const CREATE_LEADING: &str = "create-leading";
    pub const GROUP: &str = "group";
    pub const MODE: &str = "mode";
    pub const OWNER: &str = "owner";
    pub const PRESERVE_TIMESTAMPS: &str = "preserve-timestamps";
    pub const PRESERVE_CONTEXT: &str = "preserve-context";
    pub const STRIP: &str = "strip";
    pub const STRIP_PROGRAM: &str = "strip-program";
    pub const SUFFIX: &str = "suffix";
    pub const TARGET_DIRECTORY: &str = "target-directory";
    pub const NO_TARGET_DIRECTORY: &str = "no-target-directory";
    pub const VERBOSE: &str = "verbose";
    pub const SECURITY_CONTEXT: &str = "Z";
    pub const CONTEXT: &str = "context";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
    pub const FILES: &str = "files";
}

/// The backup method, as GNU's `backup-file.c` resolves it: `--backup[=CONTROL]`, `-b`,
/// the `VERSION_CONTROL` environment variable and the default (`existing`). `-S` alone
/// does **not** select a method (measured: `install -S .probebak src dst` leaves no
/// backup; uucore's `determine_backup_mode` differs — `UPSTREAM.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BackupMethod {
    /// No `-b`/`--backup`: no backup is made.
    #[default]
    None,
    /// `simple`/`never`: always `DEST` + suffix.
    Simple,
    /// `numbered`/`t`: `DEST` + `.~N~`, the first N whose name does not exist.
    Numbered,
    /// `existing`/`nil`: numbered if a numbered backup exists, simple otherwise.
    Existing,
}

/// GNU's `backup-file.c` value list, with GNU's printed order for the error block.
pub const BACKUP_VALUES: &[(&str, BackupMethod)] = &[
    ("none", BackupMethod::None),
    ("off", BackupMethod::None),
    ("simple", BackupMethod::Simple),
    ("never", BackupMethod::Simple),
    ("existing", BackupMethod::Existing),
    ("nil", BackupMethod::Existing),
    ("numbered", BackupMethod::Numbered),
    ("t", BackupMethod::Numbered),
];

/// GNU's `Valid arguments are:` block, measured verbatim (`install --backup=xyz a b`);
/// every name in it carries GNU's `quote()` locale quotes.
pub const VALID_ARGS_HELP: &str = "Valid arguments are:\n  - ‘none’, ‘off’\n  - ‘simple’, ‘never’\n  - ‘existing’, ‘nil’\n  - ‘numbered’, ‘t’";

#[derive(Clone, Debug)]
pub struct InstallArgs {
    /// The SOURCE…/DEST operands, in order (the `-t DIRECTORY` argument is not among
    /// them: it is `target_directory`).
    pub operands: Vec<OsString>,
    pub backup: BackupMethod,
    /// The backup suffix: `-S`, else `SIMPLE_BACKUP_SUFFIX`, else `~`; an empty or
    /// `/`-holding value falls back to `~` (uucore's rule, which GNU's `backup-file.c`
    /// agrees with for the environment value). Kept as an `OsString`: the suffix is
    /// file-name data, never lossy-converted.
    pub suffix: OsString,
    pub compare: bool,
    /// `-C` with a `-m` mode carrying non-permission bits (setuid/setgid/sticky): GNU
    /// warns that `-C` is ignored and carries on (measured; uucore has the same check).
    pub warning_compare_ignored: bool,
    /// `-d`: every operand is a directory to create.
    pub directory: bool,
    /// `-D`: create the leading directories of DEST.
    pub create_leading: bool,
    /// `-g GROUP` as typed; resolved in `run()` (the databases live on `RunCtx`).
    pub group: Option<OsString>,
    /// `-m MODE` as typed, syntax-checked here; the value needs the mode base, which
    /// `run()` computes.
    pub mode: Option<String>,
    /// `-o OWNER` as typed; resolved in `run()`.
    pub owner: Option<OsString>,
    pub preserve_timestamps: bool,
    pub strip: bool,
    /// `--strip-program PROGRAM`; `None` means `strip`. Kept as an `OsString`: it is a
    /// program path.
    pub strip_program: Option<OsString>,
    /// `-t DIRECTORY`.
    pub target_directory: Option<OsString>,
    /// `-T`: DEST is a normal file even when it names a directory.
    pub no_target_directory: bool,
    /// `-v`. `--debug` implies it (GNU: "--debug … Implies -v").
    pub verbose: bool,
    pub debug: bool,
}

pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("install")
        .version(<crate::Install as AppletImpl>::META.version)
        .about(
            "Copy SOURCE to DEST or multiple SOURCE(s) to existing DIRECTORY, \
                setting permission modes and owner/group.",
        )
        // No `Usage: ` prefix: the app gives it (cp/src/args.rs; G12 round 1 finding 5 —
        // the doubled `Usage: Usage: install …` in --help).
        .override_usage(
            "install [OPTION]... [-T] SOURCE DEST\n  \
             or:  install [OPTION]... SOURCE... DIRECTORY\n  \
             or:  install [OPTION]... -t DIRECTORY SOURCE...\n  \
             or:  install [OPTION]... -d DIRECTORY...",
        )
        .disable_help_flag(true)
        .disable_version_flag(true)
        .args_override_self(true)
        .infer_long_args(true)
        .arg(
            Arg::new(BACKUP)
                .long(BACKUP)
                .value_name("CONTROL")
                .num_args(0..=1)
                .require_equals(true)
                .default_missing_value("")
                .help("make a backup of each existing destination file"),
        )
        .arg(
            Arg::new(BACKUP_SHORT)
                .short('b')
                .action(ArgAction::SetTrue)
                .help("like --backup but does not accept an argument"),
        )
        .arg(
            Arg::new(IGNORED)
                .short('c')
                .action(ArgAction::SetTrue)
                .help("(ignored)"),
        )
        .arg(
            Arg::new(COMPARE)
                .short('C')
                .long(COMPARE)
                .action(ArgAction::SetTrue)
                .help(
                    "compare content of source and destination files, and if no \
                       change to content, ownership, and permissions, do not \
                       modify the destination at all",
                ),
        )
        .arg(
            Arg::new(DIRECTORY)
                .short('d')
                .long(DIRECTORY)
                .action(ArgAction::SetTrue)
                .help(
                    "treat all arguments as directory names; create all \
                       components of the specified directories",
                ),
        )
        .arg(
            Arg::new(CREATE_LEADING)
                .short('D')
                .action(ArgAction::SetTrue)
                .help(
                    "create all leading components of DEST except the last, or all \
                       components of --target-directory, then copy SOURCE to DEST",
                ),
        )
        .arg(
            Arg::new(DEBUG)
                .long(DEBUG)
                .action(ArgAction::SetTrue)
                .help("explain how a file is copied.  Implies -v"),
        )
        .arg(
            Arg::new(GROUP)
                .short('g')
                .long(GROUP)
                .value_name("GROUP")
                .num_args(1)
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString))
                .help("set group ownership, instead of process' current group"),
        )
        .arg(
            Arg::new(MODE)
                .short('m')
                .long(MODE)
                .value_name("MODE")
                .num_args(1)
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString))
                .help("set permission mode (as in chmod), instead of rwxr-xr-x"),
        )
        .arg(
            Arg::new(OWNER)
                .short('o')
                .long(OWNER)
                .value_name("OWNER")
                .num_args(1)
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString))
                .help("set ownership (super-user only)"),
        )
        .arg(
            Arg::new(PRESERVE_TIMESTAMPS)
                .short('p')
                .long(PRESERVE_TIMESTAMPS)
                .action(ArgAction::SetTrue)
                .help(
                    "apply access/modification times of SOURCE files to \
                       corresponding destination files",
                ),
        )
        .arg(
            Arg::new(STRIP)
                .short('s')
                .long(STRIP)
                .action(ArgAction::SetTrue)
                .help("strip symbol tables"),
        )
        .arg(
            Arg::new(STRIP_PROGRAM)
                .long(STRIP_PROGRAM)
                .value_name("PROGRAM")
                .num_args(1)
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString))
                .help("program used to strip binaries"),
        )
        .arg(
            Arg::new(SUFFIX)
                .short('S')
                .long(SUFFIX)
                .value_name("SUFFIX")
                .num_args(1)
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString))
                .help("override the usual backup suffix"),
        )
        // G12 round 2 finding 1: `-t` is `Append`, so clap itself counts every occurrence
        // in every spelling it parses (`-t d`, `-td`, `-vte`, `--target-directory d`,
        // `--target-directory=d`, abbreviations) — the hand-written argv scan this
        // replaced (round 1) miscounted a bundle whose last letter is `-t` after
        // another option's letter (`-mt a`: the `t` is `-m`'s value) and missed an
        // attached pair (`-te -td a`). `parse()` reads the count with `get_many`.
        // G12 round 2 finding 2: `allow_hyphen_values`, as `-m` has had (getopt takes
        // the next argument whatever it is).
        .arg(
            Arg::new(TARGET_DIRECTORY)
                .short('t')
                .long(TARGET_DIRECTORY)
                .value_name("DIRECTORY")
                .num_args(1)
                .action(ArgAction::Append)
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString))
                .help("copy all SOURCE arguments into DIRECTORY"),
        )
        .arg(
            Arg::new(NO_TARGET_DIRECTORY)
                .short('T')
                .long(NO_TARGET_DIRECTORY)
                .action(ArgAction::SetTrue)
                .help("treat DEST as a normal file"),
        )
        .arg(
            Arg::new(VERBOSE)
                .short('v')
                .long(VERBOSE)
                .action(ArgAction::SetTrue)
                .help("print the name of each created file or directory"),
        )
        // Spec card §3: listed so `--help` shows GNU's text, refused by `parse()`.
        .arg(
            Arg::new(PRESERVE_CONTEXT)
                .long(PRESERVE_CONTEXT)
                .action(ArgAction::SetTrue)
                .help("preserve SELinux security context"),
        )
        .arg(
            Arg::new(SECURITY_CONTEXT)
                .short('Z')
                .action(ArgAction::SetTrue)
                .help(
                    "set SELinux security context of destination file and each \
                       created directory to default type",
                ),
        )
        .arg(
            Arg::new(CONTEXT)
                .long(CONTEXT)
                .value_name("CTX")
                .num_args(0..=1)
                .help(
                    "like -Z, or if CTX is specified then set the SELinux or SMACK \
                       security context to CTX",
                ),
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
                .num_args(0..)
                .value_parser(value_parser!(OsString)),
        )
}

/// `-m MODE` is validated here so that a bad mode is reported before any file is touched,
/// as GNU does (`mode_compile` fails in `main`). The message has **no** "Try" line: GNU's
/// `install -m 999 a b` prints `install: invalid mode '999'` and exits 1 (spec card §7
/// pitfall 6), which is `UsageError::fatal`'s form.
fn mode_spec(m: &ArgMatches) -> Result<Option<String>, UsageError> {
    let Some(os) = m.get_one::<OsString>(options::MODE) else {
        return Ok(None);
    };
    let bad = || {
        UsageError::fatal(
            format!(
                "invalid mode {}",
                quote_name(os.as_os_str(), QuoteStyle::Locale)
            ),
            1,
        )
    };
    // A mode specification is ASCII, so bytes that are not valid UTF-8 are not a mode;
    // the message still carries them (quoting works on bytes).
    let Some(spec) = os.to_str() else {
        return Err(bad());
    };
    // The syntax is the same whatever the base: `parse_gnu_mode` rejects the same
    // specifications from any base (0755 and 999 are the measured pair, card §7).
    if parse_gnu_mode(spec, 0, 0).is_err() && parse_gnu_mode(spec, S_IFDIR_BASE, 0).is_err() {
        return Err(bad());
    }
    Ok(Some(spec.to_owned()))
}

/// `S_IFDIR`: the mode base that makes `X` mean `x`, for the `-d`/`-D` directories.
pub const S_IFDIR_BASE: u32 = 0o040000;

/// GNU's method resolution (`backup-file.c` via `install.c`): `--backup=CONTROL` wins,
/// then `VERSION_CONTROL`, then the default `existing`; `-b` alone also reads
/// `VERSION_CONTROL`. An unknown or ambiguous value is an error with GNU's wording
/// (measured: `invalid argument ‘xyz’ for ‘backup type’` + the `Valid arguments are:`
/// block + the Try line, exit 1). `suffix_given` is GNU's `opt_suffix` fallback: a
/// `--suffix` specification on the command line **implies** `--backup` (install.c:
/// `backup = (backup || opt_suffix) ? BACKUP_EXISTING : 0`, measured: `install -S .bak
/// a b` leaves `b.bak` — G12 round 1 finding 2). The fallback applies to the option's
/// presence, not its value: `-S ''` and `-S a/b` select the method too (the suffix then
/// falls back to `~`; measured: `install -S '' a b` leaves `b~`).
fn backup_method(
    m: &clap::ArgMatches,
    ctx: &ParseCtx,
    suffix_given: bool,
) -> Result<BackupMethod, UsageError> {
    use options::*;
    let env_ctl = ctx.env.get(std::ffi::OsStr::new("VERSION_CONTROL"));
    let pick = |value: &[u8], origin: &str| -> Result<BackupMethod, UsageError> {
        // GNU byte-compares the control value against the ASCII names; a value that is
        // not valid UTF-8 matches none of them and is invalid. Its bytes are quoted in
        // the message (an error message, so the platform conversion is allowed).
        let hits: Vec<&(&str, BackupMethod)> = match std::str::from_utf8(value) {
            Ok(t) => BACKUP_VALUES
                .iter()
                .filter(|(v, _)| v.starts_with(t))
                .collect(),
            Err(_) => Vec::new(),
        };
        let quoted_value = quote_name(
            crate::platform::os_string_from_bytes(value).as_os_str(),
            QuoteStyle::Locale,
        );
        let quoted_origin = quote_name(std::ffi::OsStr::new(origin), QuoteStyle::Locale);
        match hits.len() {
            1 => Ok(hits[0].1),
            0 => Err(UsageError::new(format!(
                "invalid argument {quoted_value} for {quoted_origin}\n{VALID_ARGS_HELP}"
            ))),
            _ => Err(UsageError::new(format!(
                "ambiguous argument {quoted_value} for {quoted_origin}\n{VALID_ARGS_HELP}"
            ))),
        }
    };
    if m.contains_id(BACKUP) {
        return match m.get_one::<String>(BACKUP) {
            Some(c) if !c.is_empty() => pick(c.as_bytes(), "backup type"),
            _ => match env_ctl {
                Some(v) => pick(v.as_encoded_bytes(), "$VERSION_CONTROL"),
                None => Ok(BackupMethod::Existing),
            },
        };
    }
    if m.get_flag(BACKUP_SHORT) {
        return match env_ctl {
            Some(v) => pick(v.as_encoded_bytes(), "$VERSION_CONTROL"),
            None => Ok(BackupMethod::Existing),
        };
    }
    if suffix_given {
        return Ok(BackupMethod::Existing);
    }
    Ok(BackupMethod::None)
}

/// GNU's suffix resolution: `--suffix`, else `SIMPLE_BACKUP_SUFFIX`, else `~`; an empty
/// value or one holding `/` falls back to `~` (uucore's rule). The result stays an
/// `OsString`: the suffix is file-name data.
fn suffix_spec(m: &clap::ArgMatches, ctx: &ParseCtx) -> OsString {
    let suffix = match m.get_one::<OsString>(options::SUFFIX) {
        Some(s) => s.clone(),
        None => ctx
            .env
            .get(std::ffi::OsStr::new("SIMPLE_BACKUP_SUFFIX"))
            .cloned()
            .unwrap_or_else(|| OsString::from("~")),
    };
    if suffix.is_empty() || suffix.as_encoded_bytes().contains(&b'/') {
        OsString::from("~")
    } else {
        suffix
    }
}

pub fn parse(m: &clap::ArgMatches, ctx: &ParseCtx) -> Result<InstallArgs, UsageError> {
    use options::*;
    // Spec card §3: out of scope, refused with GNU's own words (measured against the
    // card, not the reference: the pinned reference has SELinux, gvnix does not).
    if m.get_flag(SECURITY_CONTEXT) || m.contains_id(CONTEXT) || m.get_flag(PRESERVE_CONTEXT) {
        return Err(UsageError::fatal("SELinux is not supported", 1));
    }
    // GNU checks the `-d` combinations before anything else (measured: `install -d -s`
    // and `install -d -t x` say their errors even with no operands), both fatal with no
    // Try line.
    if m.get_flag(DIRECTORY) && m.get_flag(STRIP) {
        return Err(UsageError::fatal(
            "the strip option may not be used when installing a directory",
            1,
        ));
    }
    // `-t` is an `Append` argument, so every occurrence clap parsed is in `get_many`
    // (G12 round 2 finding 1).
    let td_values: Vec<&OsString> = m
        .get_many::<OsString>(TARGET_DIRECTORY)
        .map(|v| v.collect())
        .unwrap_or_default();
    if m.get_flag(DIRECTORY) && !td_values.is_empty() {
        return Err(UsageError::fatal(
            "target directory not allowed when installing a directory",
            1,
        ));
    }
    let suffix = suffix_spec(m, ctx);
    // GNU resolves the backup method before the operand check (measured:
    // `install --backup=xyz` alone prints the invalid-argument error, not `missing file
    // operand`).
    let backup = backup_method(m, ctx, m.contains_id(SUFFIX))?;
    let operands: Vec<OsString> = m
        .get_many::<OsString>(FILES)
        .map(|v| v.cloned().collect())
        .unwrap_or_default();
    if td_values.len() > 1 {
        // Measured: `install -t e -t d a`, `--target-directory e --target-directory d a`
        // and `-t e -t d` (no operands) all say `multiple target directories specified`,
        // exit 1, nothing installed. It comes before the operand check (measured: the no
        // -operands case says this, not `missing file operand`) and before the -t/-T
        // conflict. G12 round 2 finding 1: the count is clap's own (`Append` keeps every
        // occurrence, in every spelling clap parses; `args_override_self` applies only to
        // `Set`-style actions), replacing the hand-written argv scan of round 1 that
        // miscounted `-te -td a` and `-t d -mt a`.
        return Err(UsageError::fatal(
            "multiple target directories specified",
            1,
        ));
    }
    if operands.is_empty() {
        // install.c: `error (0, 0, _("missing file operand"))` then the usage's Try line.
        return Err(UsageError::new("missing file operand"));
    }
    if !m.get_flag(DIRECTORY) && !m.contains_id(TARGET_DIRECTORY) && operands.len() < 2 {
        // Measured: `install a` alone says `missing destination file operand after 'a'`
        // (quoteaf, straight quotes) + the Try line (card §7 pitfall 4). `operands` is
        // non-empty here (the check above returned), so the single operand is the one to
        // name; the `None` arm is unreachable and keeps the code total.
        let after = match operands.last() {
            Some(o) => quote_name(o.as_os_str(), QuoteStyle::ShellEscapeAlways),
            None => quote_name(std::ffi::OsStr::new(""), QuoteStyle::ShellEscapeAlways),
        };
        return Err(UsageError::new(format!(
            "missing destination file operand after {after}"
        )));
    }
    if !td_values.is_empty() && m.get_flag(NO_TARGET_DIRECTORY) {
        // Measured: `install: cannot combine --target-directory (-t) and
        // --no-target-directory (-T)`, exit 1, no Try line.
        return Err(UsageError::fatal(
            "cannot combine --target-directory (-t) and --no-target-directory (-T)",
            1,
        ));
    }
    if m.get_flag(NO_TARGET_DIRECTORY) && operands.len() > 2 {
        // Measured: `install -T a b c` says `extra operand 'c'` (quoteaf) + the Try line,
        // exit 1; `-T` takes exactly two operands.
        return Err(UsageError::new(format!(
            "extra operand {}",
            quote_name(operands[2].as_os_str(), QuoteStyle::ShellEscapeAlways)
        )));
    }
    let mode = mode_spec(m)?;
    if m.get_flag(COMPARE) && m.get_flag(PRESERVE_TIMESTAMPS) {
        // Measured: + the Try line, exit 1; GNU checks it before the `-s` conflict.
        return Err(UsageError::new(
            "options --compare (-C) and --preserve-timestamps are mutually exclusive",
        ));
    }
    if m.get_flag(COMPARE) && m.get_flag(STRIP) {
        // Measured: `install: options --compare (-C) and --strip are mutually exclusive`
        // + the Try line, exit 1; it comes after the mode check (`-C -s -m 999 a b` says
        // `invalid mode`) and after the -t/-T conflict, and uucore's wording differs
        // (`UPSTREAM.md`).
        return Err(UsageError::new(
            "options --compare (-C) and --strip are mutually exclusive",
        ));
    }
    // GNU: `-C` with a mode that has non-permission bits warns that `-C` is ignored
    // (measured: `-C -m 1644 a b`; uucore checks `0o7000` the same way).
    let warning_compare_ignored = m.get_flag(COMPARE)
        && mode
            .as_deref()
            .is_some_and(|spec| parse_gnu_mode(spec, 0, 0).is_ok_and(|mode| mode & 0o7000 != 0));
    Ok(InstallArgs {
        operands,
        backup,
        suffix,
        compare: m.get_flag(COMPARE),
        warning_compare_ignored,
        directory: m.get_flag(DIRECTORY),
        create_leading: m.get_flag(CREATE_LEADING),
        group: m.get_one::<OsString>(GROUP).cloned(),
        mode,
        owner: m.get_one::<OsString>(OWNER).cloned(),
        preserve_timestamps: m.get_flag(PRESERVE_TIMESTAMPS),
        strip: m.get_flag(STRIP),
        strip_program: m.get_one::<OsString>(STRIP_PROGRAM).cloned(),
        target_directory: td_values.first().map(|t| (*t).clone()),
        no_target_directory: m.get_flag(NO_TARGET_DIRECTORY),
        verbose: m.get_flag(VERBOSE) || m.get_flag(DEBUG),
        debug: m.get_flag(DEBUG),
    })
}

#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "install".into(),
        args: args.iter().map(OsString::from).collect(),
        ..Default::default()
    }
}

#[cfg(test)]
pub(crate) fn matches_for(args: &[&str]) -> clap::ArgMatches {
    command()
        .try_get_matches_from(std::iter::once("install").chain(args.iter().copied()))
        .unwrap_or_else(|e| panic!("parse failed for {args:?}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(args: &[&str]) -> InstallArgs {
        let m = matches_for(args);
        parse(&m, &ctx_for(args)).expect("parse")
    }

    /// Spec card §2: every in-scope flag reaches its field. (`-C` and `-s` are mutually
    /// exclusive, so the strip program is tested here and `-C` on its own below.)
    #[test]
    fn every_flag_is_read() {
        let x = a(&[
            "-b",
            "-c",
            "-D",
            "-g",
            "grp",
            "-m",
            "640",
            "-o",
            "usr",
            "-p",
            "-s",
            "--strip-program",
            "sp",
            "-S",
            ".bak",
            "-t",
            "tdir",
            "-v",
            "s1",
            "s2",
        ]);
        assert_eq!(x.backup, BackupMethod::Existing);
        assert!(x.create_leading && x.preserve_timestamps && x.strip && x.verbose);
        assert!(!x.compare);
        assert_eq!(x.group.as_deref().map(|g| g.to_str()), Some(Some("grp")));
        assert_eq!(x.owner.as_deref().map(|g| g.to_str()), Some(Some("usr")));
        assert_eq!(x.mode.as_deref(), Some("640"));
        assert_eq!(
            x.strip_program.as_deref().map(|s| s.to_str()),
            Some(Some("sp"))
        );
        assert_eq!(x.suffix, ".bak");
        assert_eq!(
            x.target_directory.as_deref().map(|t| t.to_str()),
            Some(Some("tdir"))
        );
        assert_eq!(x.operands.len(), 2);
        let x = a(&["-C", "s1", "s2"]);
        assert!(x.compare && !x.strip);
    }

    #[test]
    fn backup_forms() {
        assert_eq!(a(&["s", "d"]).backup, BackupMethod::None);
        assert_eq!(a(&["-b", "s", "d"]).backup, BackupMethod::Existing);
        assert_eq!(a(&["--backup", "s", "d"]).backup, BackupMethod::Existing);
        assert_eq!(
            a(&["--backup=numbered", "s", "d"]).backup,
            BackupMethod::Numbered
        );
        assert_eq!(a(&["--backup=t", "s", "d"]).backup, BackupMethod::Numbered);
        assert_eq!(a(&["--backup=off", "s", "d"]).backup, BackupMethod::None);
        assert_eq!(
            a(&["--backup=s", "s", "d"]).backup,
            BackupMethod::Simple,
            "`s` is an unambiguous prefix of `simple`"
        );
        // G12 round 1 finding 2: `-S SUFFIX` without `-b` makes a backup in GNU 9.4
        // (`--suffix` implies `--backup`, install.c's `backup_method` fallback); measured:
        // `install -S .bak a b` leaves `b.bak` (the old `b`).
        assert_eq!(a(&["-S", ".x", "s", "d"]).backup, BackupMethod::Existing);
        // The fallback suffix (`~`, from an empty or `/`-holding value) is still a
        // specification: GNU's `opt_suffix` is set by the option itself (measured:
        // `install -S '' a b` leaves `b~`, `-S a/b` leaves `c~`), so any `-S` selects
        // the method with the effective suffix.
        assert_eq!(a(&["-b", "-S", "", "s", "d"]).suffix, "~");
        assert_eq!(a(&["-b", "-S", "a/b", "s", "d"]).suffix, "~");
        assert_eq!(a(&["-S", "", "s", "d"]).backup, BackupMethod::Existing);
        assert_eq!(a(&["-S", "", "s", "d"]).suffix, "~");
        assert_eq!(a(&["-S", "a/b", "s", "d"]).backup, BackupMethod::Existing);
        assert_eq!(a(&["-S", "a/b", "s", "d"]).suffix, "~");
        // an ambiguous or unknown CONTROL is an error with GNU's Valid block.
        let e = a_err(&["--backup=n", "s", "d"]);
        assert!(
            e.messages()
                .any(|msg| msg.starts_with("ambiguous argument ‘n’")),
            "{:?}",
            e.messages().collect::<Vec<_>>()
        );
        let e = a_err(&["--backup=xyz", "s", "d"]);
        assert!(
            e.messages()
                .any(|msg| msg.starts_with("invalid argument ‘xyz’")),
            "{:?}",
            e.messages().collect::<Vec<_>>()
        );
        assert!(e.messages().any(|msg| msg.contains(VALID_ARGS_HELP)));
    }

    fn a_err(args: &[&str]) -> UsageError {
        let m = matches_for(args);
        parse(&m, &ctx_for(args)).expect_err("error")
    }

    /// GNU: `-d`, `-T`, `--debug`, `-v` set their flags; `--debug` implies `-v`.
    #[test]
    fn directory_and_debug() {
        let x = a(&["-d", "a/b"]);
        assert!(x.directory && !x.verbose);
        let x = a(&["--debug", "a", "b"]);
        assert!(x.debug && x.verbose);
        let x = a(&["-T", "a", "b"]);
        assert!(x.no_target_directory);
    }

    /// Spec card §3: the SELinux flags are refused with GNU-less words, exit 1.
    #[test]
    fn selinux_is_refused() {
        for args in [
            &["-Z", "a", "b"][..],
            &["--context", "a"][..],
            &["--preserve-context", "a"][..],
        ] {
            let m = matches_for(args);
            let e = parse(&m, &ctx_for(args)).expect_err("refused");
            assert_eq!(e.code, Some(1), "{args:?}");
        }
    }

    /// Spec card §7 pitfall 6: `invalid mode ‘999’` (GNU quotes with locale quotes),
    /// no Try line, exit 1; and the good modes parse (numeric and symbolic, card §2).
    #[test]
    fn mode_validation() {
        let m = matches_for(&["-m", "999", "a", "b"]);
        let e = parse(&m, &ctx_for(&["-m", "999", "a", "b"])).expect_err("bad mode");
        assert_eq!(e.code, Some(1));
        assert!(
            e.messages().any(|msg| msg.contains("invalid mode ‘999’")),
            "{:?}",
            e.messages().collect::<Vec<_>>()
        );
        for good in ["640", "u=rw,go=r", "0", "7777", "4755", "+w", "u+x,g-w"] {
            assert!(a(&["-m", good, "a", "b"]).mode.is_some(), "{good}");
        }
    }

    /// No operands: GNU's `missing file operand` with the Try line (04 §2).
    #[test]
    fn no_operands() {
        let m = matches_for(&[]);
        let e = parse(&m, &ctx_for(&[])).expect_err("missing operand");
        assert!(e.messages().any(|msg| msg == "missing file operand"));
    }

    /// `install -t DIR` with no SOURCE: GNU's `missing file operand` + Try line (measured).
    #[test]
    fn t_without_sources() {
        let m = matches_for(&["-t", "dir"]);
        let e = parse(&m, &ctx_for(&["-t", "dir"])).expect_err("missing operand");
        assert!(e.messages().any(|msg| msg == "missing file operand"));
    }

    /// G12 round 1 finding 3 and round 2 finding 1: `-t` given twice is fatal in GNU
    /// (`multiple target directories specified`, exit 1, nothing installed) — in both
    /// spellings and in every attached form clap parses (`-te`, `-td`, bundles). `--mode`
    /// given twice keeps its last value (already agreed); `-t` does not. The bundled `-mt`
    /// row is the argv-scan miscount the scan could not get right: the `t` is `-m`'s
    /// value (`invalid mode ‘t’`, measured), not a second `-t`.
    #[test]
    fn two_target_directories_are_fatal() {
        for args in [
            &["-t", "e", "-t", "d", "a"][..],
            &["--target-directory", "e", "--target-directory", "d", "a"][..],
            &["-t", "e", "-t", "d"][..],
            &["-te", "-td", "a"][..],
            &["-te", "-t", "d", "a"][..],
            &["-t", "e", "-td", "a"][..],
            &["-vte", "-td", "a"][..],
        ] {
            let e = a_err(args);
            assert!(
                e.messages()
                    .any(|msg| msg == "multiple target directories specified"),
                "{args:?}: {:?}",
                e.messages().collect::<Vec<_>>()
            );
            assert_eq!(e.code, Some(1), "{args:?}");
        }
    }

    /// G12 round 2 finding 1, the bundled-miscount row: in `-t d -mt a` the `t` is `-m`'s
    /// value, so GNU says `invalid mode ‘t’` (measured), not `multiple target
    /// directories specified`.
    #[test]
    fn mt_bundle_is_a_mode_not_a_second_t() {
        let e = a_err(&["-t", "d", "-mt", "a"]);
        assert!(
            e.messages().any(|msg| msg.contains("invalid mode ‘t’")),
            "{:?}",
            e.messages().collect::<Vec<_>>()
        );
    }

    /// G12 round 2 finding 2: an option value that starts with `-` is GNU's next-argument
    /// value (`allow_hyphen_values`), for every argument with a required separate value:
    /// `-S -old a b` leaves `b-old` (measured), `-o -1 a b` is `invalid user ‘-1’`.
    #[test]
    fn hyphen_values_are_accepted() {
        let x = a(&["-S", "-old", "a", "b"]);
        assert_eq!(x.suffix, "-old");
        assert_eq!(a(&["-t", "d", "-S", "-old", "a"]).suffix, "-old");
        assert_eq!(
            a(&["-o", "-1", "a", "b"])
                .owner
                .as_deref()
                .map(|o| o.to_str()),
            Some(Some("-1"))
        );
        assert_eq!(
            a(&["-g", "-grp", "a", "b"])
                .group
                .as_deref()
                .map(|g| g.to_str()),
            Some(Some("-grp"))
        );
        assert_eq!(
            a(&["-t", "-dir", "a"])
                .target_directory
                .as_deref()
                .map(|t| t.to_str()),
            Some(Some("-dir"))
        );
        assert_eq!(
            a(&["--strip-program", "-sp", "a", "b"])
                .strip_program
                .as_deref()
                .map(|s| s.to_str()),
            Some(Some("-sp"))
        );
        assert_eq!(a(&["-m", "-w", "a", "b"]).mode.as_deref(), Some("-w"));
    }

    /// G12 round 2 finding 2, the exception: `--backup`'s value is optional and only ever
    /// given with `=`, so it must NOT take a hyphen value — `--backup -v a b` stays two
    /// options (measured: GNU backs up to `b~` and copies `a` over `b`, exit 0).
    #[test]
    fn backup_does_not_take_a_hyphen_value() {
        let m = command()
            .try_get_matches_from(["install", "--backup", "-v", "a", "b"])
            .expect("clap parses --backup -v as two options");
        assert!(
            m.get_flag(options::VERBOSE),
            "`-v` was parsed: --backup took no value"
        );
        // `--backup` parsed on its own: no value was given (only `=` would give one).
        assert_eq!(
            m.get_one::<String>(options::BACKUP).map(String::len),
            Some(0)
        );
        let x = a(&["--backup", "-v", "a", "b"]);
        assert!(x.verbose && matches!(x.backup, BackupMethod::Existing));
    }

    /// Measured GNU ordering: `-d` + `-t` and `-t` + `-T` are fatal without a Try line,
    /// and both come after the operand check; a bad mode loses to the -t/-T conflict;
    /// `-C` + `-s` is a Try-line error after the mode check.
    #[test]
    fn target_directory_conflicts() {
        let e = a_err(&["-d", "-t", "x", "d1"]);
        assert!(
            e.messages()
                .any(|msg| msg == "target directory not allowed when installing a directory"),
            "{:?}",
            e.messages().collect::<Vec<_>>()
        );
        let e = a_err(&["-T", "-t", "x", "a", "b"]);
        assert!(
            e.messages().any(|msg| msg
                == "cannot combine --target-directory (-t) and --no-target-directory (-T)"),
            "{:?}",
            e.messages().collect::<Vec<_>>()
        );
        let e = a_err(&["-m", "999", "-T", "-t", "x", "a", "b"]);
        assert!(
            e.messages().any(|msg| msg.contains("cannot combine")),
            "{:?}",
            e.messages().collect::<Vec<_>>()
        );
        let e = a_err(&["-C", "-s", "-m", "999", "a", "b"]);
        assert!(
            e.messages().any(|msg| msg.contains("invalid mode")),
            "{:?}",
            e.messages().collect::<Vec<_>>()
        );
        let e = a_err(&["-C", "-s", "a", "b"]);
        assert!(
            e.messages()
                .any(|msg| msg == "options --compare (-C) and --strip are mutually exclusive"),
            "{:?}",
            e.messages().collect::<Vec<_>>()
        );
    }

    /// Card §7 pitfall 4: `install a` alone says `missing destination file operand after
    /// 'a'` + the Try line (measured; quoteaf, straight quotes).
    #[test]
    fn missing_destination() {
        let e = a_err(&["a"]);
        assert!(
            e.messages()
                .any(|msg| msg == "missing destination file operand after 'a'"),
            "{:?}",
            e.messages().collect::<Vec<_>>()
        );
        // `-d` and `-t` do not need a destination operand.
        assert!(a(&["-d", "a"]).operands.len() == 1);
        assert!(a(&["-t", "dir", "a"]).operands.len() == 1);
    }

    #[test]
    fn help_and_version_end_option_parsing() {
        // `--help` and `--version` are handled by clap's actions before `parse` runs.
        assert!(
            command()
                .try_get_matches_from(["install", "--help"])
                .is_err()
        );
    }
}
