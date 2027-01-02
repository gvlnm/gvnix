//! The command line (`tar.c`, `names.c`).
//!
//! Options, folders (`-C`), patterns and names work in the order they are typed, so they are
//! read one after the other, and what belongs to the names becomes a list of [`Item`]s.

use super::filter::Method;
use super::header::Stamp;
use super::names::{Pattern, Rule, colon, quoted, unquote};
use super::reader::Format;
use gvnix_applet_api::getopt::{LongMatch, OptTable, ValueKind};
use gvnix_applet_api::gnu::parse_gnu_date_zoned;
use gvnix_applet_api::prelude::*;
use gvnix_compress::opts::os_from_bytes;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Create,
    Extract,
    List,
    Append,
    Update,
}

/// What happens to files that are there already.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Old {
    /// Another file is removed first; a folder stays.
    #[default]
    Replace,
    /// An error.
    Keep,
    Skip,
    Newer,
    /// A file is written in its place.
    Overwrite,
    /// Everything is removed first.
    Unlink,
}

impl Item {
    /// What did not work on any name.
    pub fn no_effect(&self) -> String {
        let with = |o: &str, v: &OsStr| format!("{o} {} has no effect", quoted(bytes(v)));
        match self {
            Item::Chdir(d) => with("-C", d),
            Item::Exclude(p) => with("--exclude", &os_from_bytes(&p.text)),
            Item::ExcludeFrom(f, _) => with("--exclude-from", f),
            Item::Vcs => "--exclude-vcs has no effect".into(),
            Item::Backups => "--exclude-backups has no effect".into(),
            Item::Setting(o) => format!("--{o} has no effect"),
            Item::Name(_) | Item::List(..) => String::new(),
        }
    }
}

impl Old {
    fn option(self) -> &'static str {
        match self {
            Old::Replace => "--overwrite-dir",
            Old::Keep => "--keep-old-files",
            Old::Skip => "--skip-old-files",
            Old::Newer => "--keep-newer-files",
            Old::Overwrite => "--overwrite",
            Old::Unlink => "--unlink-first",
        }
    }
}

/// `--owner`, `--group`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Who {
    pub name: Option<String>,
    pub id: Option<u32>,
}

/// `--mtime`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum When {
    At(Stamp),
    /// The time of this file.
    Of(OsString),
}

/// How the lines of a list (`-T`) are read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListRule {
    /// The names end with a NUL.
    pub null: bool,
    pub unquote: bool,
    /// A line that starts with `-` is a name.
    pub verbatim: bool,
}

/// What belongs to the names, in the order it was typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Name(Pattern),
    Chdir(OsString),
    List(OsString, ListRule, Rule),
    Exclude(Pattern),
    ExcludeFrom(OsString, Rule),
    Vcs,
    Backups,
    /// An option that is already in the rules of the names: only to say that it came too late.
    Setting(String),
}

/// Everything that was asked for.
#[derive(Clone, Debug)]
pub struct TarArgs {
    pub usage: bool,
    pub mode: Mode,
    /// `-`: standard input or output.
    pub file: OsString,
    /// `-f` was there.
    pub file_given: bool,
    pub items: Vec<Item>,
    /// Neither `--wildcards` nor `--no-wildcards` was there.
    pub wild_hint: bool,
    pub format: Format,
    pub method: Option<Method>,
    pub verbose: u8,
    pub sort: bool,
    pub owner: Who,
    pub group: Who,
    pub mtime: Option<When>,
    /// The date as it was typed.
    pub mtime_text: Option<String>,
    pub clamp: bool,
    pub change_mode: Option<String>,
    pub numeric: bool,
    pub dereference: bool,
    pub hard_dereference: bool,
    pub absolute: bool,
    pub same_owner: Option<bool>,
    pub same_mode: Option<bool>,
    pub old: Old,
    pub touch: bool,
    pub strip: usize,
    pub to_stdout: bool,
    pub totals: bool,
    pub ignore_zeros: bool,
    /// Blocks of 512 bytes in a record.
    pub blocking: u64,
    pub one_file_system: bool,
    pub ignore_failed_read: bool,
    pub show_transformed: bool,
    pub full_time: bool,
    /// Warnings that are not wanted.
    pub quiet: BTreeSet<&'static str>,
    pub tz: Tz,
    pub stdin_tty: bool,
    pub stdout_tty: bool,
}

impl TarArgs {
    /// Whether the output is rows.
    pub fn lists(&self) -> bool {
        self.mode == Mode::List && !self.usage
    }

    pub fn is_stdio(&self) -> bool {
        self.file == "-"
    }
}

/// The options without a value: long name, letter, help.
const FLAGS: [(&str, Option<char>, &str); 50] = [
    ("create", Some('c'), "create a new archive"),
    ("extract", Some('x'), "extract files from an archive"),
    ("list", Some('t'), "list the contents of an archive"),
    ("append", Some('r'), "append files to the end of an archive"),
    (
        "update",
        Some('u'),
        "only append files newer than copy in archive",
    ),
    (
        "keep-old-files",
        Some('k'),
        "don't replace existing files when extracting, treat them as errors",
    ),
    (
        "skip-old-files",
        None,
        "don't replace existing files when extracting, silently skip over them",
    ),
    (
        "keep-newer-files",
        None,
        "don't replace existing files that are newer than their archive copies",
    ),
    (
        "overwrite",
        None,
        "overwrite existing files when extracting",
    ),
    (
        "unlink-first",
        Some('U'),
        "remove each file prior to extracting over it",
    ),
    (
        "overwrite-dir",
        None,
        "overwrite metadata of existing directories when extracting (default)",
    ),
    ("to-stdout", Some('O'), "extract files to standard output"),
    (
        "clamp-mtime",
        None,
        "only set time when the file is more recent than what was given with --mtime",
    ),
    ("touch", Some('m'), "don't extract file modified time"),
    (
        "same-owner",
        None,
        "try extracting files with the same ownership as exists in the archive (default for superuser)",
    ),
    (
        "no-same-owner",
        None,
        "extract files as yourself (default for ordinary users)",
    ),
    (
        "numeric-owner",
        None,
        "always use numbers for user/group names",
    ),
    (
        "preserve-permissions",
        Some('p'),
        "extract information about file permissions (default for superuser)",
    ),
    (
        "no-same-permissions",
        None,
        "apply the user's umask when extracting permissions from the archive (default for ordinary users)",
    ),
    ("posix", None, "same as --format=posix"),
    (
        "auto-compress",
        Some('a'),
        "use archive suffix to determine the compression program",
    ),
    (
        "no-auto-compress",
        None,
        "do not use archive suffix to determine the compression program",
    ),
    ("gzip", Some('z'), "filter the archive through gzip"),
    ("bzip2", Some('j'), "filter the archive through bzip2"),
    ("xz", Some('J'), "filter the archive through xz"),
    ("zstd", None, "filter the archive through zstd"),
    (
        "one-file-system",
        None,
        "stay in local file system when creating archive",
    ),
    (
        "absolute-names",
        Some('P'),
        "don't strip leading '/'s from file names",
    ),
    (
        "dereference",
        Some('h'),
        "follow symlinks; archive and dump the files they point to",
    ),
    (
        "hard-dereference",
        None,
        "follow hard links; archive and dump the files they refer to",
    ),
    (
        "ignore-failed-read",
        None,
        "do not exit with nonzero on unreadable files",
    ),
    (
        "ignore-zeros",
        Some('i'),
        "ignore zeroed blocks in archive (means EOF)",
    ),
    ("utc", None, "print file modification times in UTC"),
    ("full-time", None, "print file time to its full resolution"),
    (
        "show-transformed-names",
        None,
        "show file or archive names after transformation",
    ),
    ("verbose", Some('v'), "verbosely list files processed"),
    (
        "null",
        None,
        "-T reads null-terminated names; implies --verbatim-files-from",
    ),
    (
        "no-null",
        None,
        "disable the effect of the previous --null option",
    ),
    (
        "unquote",
        None,
        "unquote input file or member names (default)",
    ),
    (
        "no-unquote",
        None,
        "do not unquote input file or member names",
    ),
    (
        "verbatim-files-from",
        None,
        "-T reads file names verbatim (no escape or option handling)",
    ),
    (
        "no-verbatim-files-from",
        None,
        "-T treats file names starting with dash as options (default)",
    ),
    (
        "exclude-vcs",
        None,
        "exclude version control system directories",
    ),
    ("exclude-backups", None, "exclude backup and lock files"),
    ("recursion", None, "recurse into directories (default)"),
    (
        "no-recursion",
        None,
        "avoid descending automatically in directories",
    ),
    ("anchored", None, "patterns match file name start"),
    (
        "no-anchored",
        None,
        "patterns match after any '/' (default for exclusion)",
    ),
    ("ignore-case", None, "ignore case"),
    ("no-ignore-case", None, "case sensitive matching (default)"),
];
const MATCH_FLAGS: [(&str, &str); 4] = [
    ("wildcards", "use wildcards (default for exclusion)"),
    ("no-wildcards", "verbatim string matching"),
    (
        "wildcards-match-slash",
        "wildcards match '/' (default for exclusion)",
    ),
    ("no-wildcards-match-slash", "wildcards do not match '/'"),
];

/// The options with a value: long name, letter, value, help.
const VALUES: [(&str, Option<char>, &str, &str); 16] = [
    ("file", Some('f'), "ARCHIVE", "use archive file ARCHIVE"),
    ("directory", Some('C'), "DIR", "change to directory DIR"),
    (
        "files-from",
        Some('T'),
        "FILE",
        "get names to extract or create from FILE",
    ),
    (
        "add-file",
        None,
        "FILE",
        "add given FILE to the archive (useful if its name starts with a dash)",
    ),
    (
        "exclude",
        None,
        "PATTERN",
        "exclude files, given as a PATTERN",
    ),
    (
        "exclude-from",
        Some('X'),
        "FILE",
        "exclude patterns listed in FILE",
    ),
    (
        "strip-components",
        None,
        "NUMBER",
        "strip NUMBER leading components from file names on extraction",
    ),
    (
        "format",
        Some('H'),
        "FORMAT",
        "create archive of the given format: gnu (default), ustar, pax or posix",
    ),
    ("owner", None, "NAME", "force NAME as owner for added files"),
    ("group", None, "NAME", "force NAME as group for added files"),
    (
        "mtime",
        None,
        "DATE-OR-FILE",
        "set mtime for added files from DATE-OR-FILE",
    ),
    (
        "mode",
        None,
        "CHANGES",
        "force (symbolic) mode CHANGES for added files",
    ),
    (
        "sort",
        None,
        "ORDER",
        "directory sorting order: none (default) or name",
    ),
    (
        "blocking-factor",
        Some('b'),
        "BLOCKS",
        "BLOCKS x 512 bytes per record",
    ),
    (
        "record-size",
        None,
        "NUMBER",
        "NUMBER of bytes per record, multiple of 512",
    ),
    ("warning", None, "KEYWORD", "warning control"),
];

const ALIASES: [(&str, &str); 7] = [
    ("extract", "get"),
    ("gzip", "gunzip"),
    ("gzip", "ungzip"),
    ("preserve-permissions", "same-permissions"),
    ("show-transformed-names", "show-stored-names"),
    ("posix", "pax"),
    ("one-file-system", "xdev"),
];

/// Accepted without an effect: gvnix does this always, or never.
const IGNORED: [(&str, Option<char>); 12] = [
    ("seek", Some('n')),
    ("no-seek", None),
    ("no-check-device", None),
    ("check-device", None),
    ("delay-directory-restore", None),
    ("no-delay-directory-restore", None),
    ("preserve-order", Some('s')),
    ("read-full-records", Some('B')),
    ("no-xattrs", None),
    ("no-selinux", None),
    ("no-acls", None),
    ("force-local", None),
];

/// Work on the names after them.
const POSITIONAL: [&str; 16] = [
    "null",
    "no-null",
    "unquote",
    "no-unquote",
    "verbatim-files-from",
    "no-verbatim-files-from",
    "recursion",
    "no-recursion",
    "anchored",
    "no-anchored",
    "ignore-case",
    "no-ignore-case",
    "wildcards",
    "no-wildcards",
    "wildcards-match-slash",
    "no-wildcards-match-slash",
];

/// Options of GNU tar that are refused (LIMITATIONS).
const REFUSED: [(&str, Option<char>); 35] = [
    ("catenate", Some('A')),
    ("concatenate", None),
    ("delete", None),
    // `--diff` is the core's: a list against a snapshot
    ("compare", Some('d')),
    ("test-label", None),
    ("sparse", Some('S')),
    ("incremental", Some('G')),
    ("verify", Some('W')),
    ("remove-files", None),
    ("recursive-unlink", None),
    ("no-overwrite-dir", None),
    ("keep-directory-symlink", None),
    ("ignore-command-error", None),
    ("no-ignore-command-error", None),
    ("xattrs", None),
    ("selinux", None),
    ("acls", None),
    ("multi-volume", Some('M')),
    ("old-archive", None),
    ("portability", None),
    ("compress", Some('Z')),
    ("uncompress", None),
    ("lzip", None),
    ("lzma", None),
    ("lzop", None),
    ("check-links", Some('l')),
    ("block-number", Some('R')),
    ("show-defaults", None),
    ("show-snapshot-field-ranges", None),
    ("show-omitted-dirs", None),
    ("interactive", Some('w')),
    ("confirmation", None),
    ("exclude-caches", None),
    ("exclude-caches-under", None),
    ("exclude-caches-all", None),
];
const REFUSED_WITH: [(&str, Option<char>); 41] = [
    ("hole-detection", None),
    ("sparse-version", None),
    ("listed-incremental", Some('g')),
    ("level", None),
    ("to-command", None),
    ("owner-map", None),
    ("group-map", None),
    ("xattrs-include", None),
    ("xattrs-exclude", None),
    ("rmt-command", None),
    ("rsh-command", None),
    ("tape-length", Some('L')),
    ("info-script", Some('F')),
    ("new-volume-script", None),
    ("volno-file", None),
    ("pax-option", None),
    ("label", Some('V')),
    ("use-compress-program", Some('I')),
    ("starting-file", Some('K')),
    ("newer", Some('N')),
    ("after-date", None),
    ("newer-mtime", None),
    ("suffix", None),
    ("transform", None),
    ("xform", None),
    ("checkpoint-action", None),
    ("index-file", None),
    ("quoting-style", None),
    ("quote-chars", None),
    ("no-quote-chars", None),
    ("exclude-tag", None),
    ("exclude-ignore", None),
    ("exclude-ignore-recursive", None),
    ("exclude-tag-under", None),
    ("exclude-tag-all", None),
    // the value is optional
    ("occurrence", None),
    ("one-top-level", None),
    ("atime-preserve", None),
    ("backup", None),
    ("checkpoint", None),
    ("exclude-vcs-ignores", None),
];
const OPTIONAL: [&str; 6] = [
    "occurrence",
    "one-top-level",
    "atime-preserve",
    "backup",
    "checkpoint",
    "exclude-vcs-ignores",
];

/// The keywords of `--warning`, in the order of GNU's message. Some never come here.
const WARNINGS: [&str; 27] = [
    "all",
    "alone-zero-block",
    "bad-dumpdir",
    "cachedir",
    "contiguous-cast",
    "file-changed",
    "file-ignored",
    "file-removed",
    "file-shrank",
    "file-unchanged",
    "filename-with-nuls",
    "ignore-archive",
    "ignore-newer",
    "new-directory",
    "rename-directory",
    "symlink-cast",
    "timestamp",
    "unknown-cast",
    "unknown-keyword",
    "xdev",
    "decompress-program",
    "existing-file",
    "xattr-write",
    "record-size",
    "failed-read",
    "missing-zero-blocks",
    "verbose",
];

const USAGE_LINE: &str = "Usage: tar [OPTION...] [FILE]...\n";

/// The option table.
pub fn command(name: &'static str, version: &'static str) -> clap::Command {
    let mut c = clap::Command::new(name)
        .version(version)
        .about(
            "Save many files together into a single archive, and restore individual files from \
             the archive.",
        )
        .override_usage("tar [OPTION...] [FILE]...")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .infer_long_args(true);
    let flag = |long: &'static str, short: Option<char>| {
        let mut a = Arg::new(long).long(long).action(ArgAction::Count);
        if let Some(s) = short {
            a = a.short(s);
        }
        a.visible_aliases(ALIASES.iter().filter(|(l, _)| *l == long).map(|(_, a)| *a))
    };
    let value = |long: &'static str, short: Option<char>, name: &'static str| {
        let mut a = Arg::new(long)
            .long(long)
            .value_name(name)
            .action(ArgAction::Append)
            .value_parser(value_parser!(OsString))
            .allow_hyphen_values(true);
        if let Some(s) = short {
            a = a.short(s);
        }
        match name {
            "DIR" => a.value_hint(clap::ValueHint::DirPath),
            "FILE" | "ARCHIVE" | "DATE-OR-FILE" => a.value_hint(clap::ValueHint::FilePath),
            _ => a,
        }
    };
    for (long, short, help) in FLAGS {
        c = c.arg(flag(long, short).help(help));
    }
    for (long, help) in MATCH_FLAGS {
        c = c.arg(flag(long, None).help(help));
    }
    for (long, short, name, help) in VALUES {
        c = c.arg(value(long, short, name).help(help));
    }
    c = c
        .arg(
            Arg::new("totals")
                .long("totals")
                .value_name("SIGNAL")
                .num_args(0..=1)
                .require_equals(true)
                .action(ArgAction::Append)
                .value_parser(value_parser!(OsString))
                .help("print total bytes after processing the archive (without SIGNAL)"),
        )
        .arg(
            Arg::new("o")
                .short('o')
                .action(ArgAction::Count)
                .help("when extracting, same as --no-same-owner"),
        )
        .arg(
            Arg::new("usage")
                .long("usage")
                .action(ArgAction::Count)
                .help("give a short usage message"),
        )
        .arg(
            Arg::new("help")
                .long("help")
                .short('?')
                .action(ArgAction::Help)
                .help("give this help list"),
        )
        .arg(
            Arg::new("version")
                .long("version")
                .action(ArgAction::Version)
                .help("print program version"),
        );
    for (long, short) in IGNORED.into_iter().chain(REFUSED) {
        c = c.arg(flag(long, short).hide(true));
    }
    for (long, short) in REFUSED_WITH {
        let mut a = value(long, short, "VALUE").hide(true);
        if OPTIONAL.contains(&long) {
            a = a.num_args(0..=1).require_equals(true);
        }
        c = c.arg(a);
    }
    c.arg(
        Arg::new("FILE")
            .num_args(0..)
            .action(ArgAction::Append)
            .value_parser(value_parser!(OsString))
            .value_hint(clap::ValueHint::AnyPath),
    )
}

/// The line after an option error.
pub fn usage_hint() -> String {
    "Try 'tar --help' or 'tar --usage' for more information.\n".into()
}

/// The text of `--usage`.
pub fn usage_text() -> &'static str {
    USAGE_LINE
}

fn usage(message: impl Into<String>) -> UsageError {
    UsageError::new(message).with_code(2)
}

/// An error GNU ends with two lines.
fn fatal(message: impl std::fmt::Display) -> UsageError {
    UsageError::fatal(
        format!("{message}\ntar: Error is not recoverable: exiting now"),
        2,
    )
}

fn bytes(s: &OsStr) -> &[u8] {
    s.as_encoded_bytes()
}

fn show(s: &OsStr) -> String {
    colon(bytes(s))
}

/// A word of the command line: an option with its value, or a name.
enum Word {
    Option(String, Option<OsString>),
    Name(OsString),
}

/// The words in order. The core has refused what the table does not know.
fn words(args: &[OsString], table: &OptTable) -> Result<Vec<Word>, UsageError> {
    let mut v = Vec::new();
    let mut it = args.iter();
    let missing = |what: &str| UsageError::new(format!("option requires an argument -- '{what}'"));
    // the old form: letters without a dash, and then their values in the same order
    if let Some(first) = args.first()
        && !bytes(first).starts_with(b"-")
    {
        it.next();
        for c in bytes(first) {
            let c = *c as char;
            let value = match table.short(c) {
                None => {
                    return Err(UsageError::new(format!("invalid option -- '{c}'")).with_code(64));
                }
                Some(ValueKind::Required) => Some(
                    it.next()
                        .cloned()
                        .ok_or_else(|| usage(format!("Old option '{c}' requires an argument.")))?,
                ),
                Some(_) => None,
            };
            v.push(Word::Option(long_of(c).into(), value));
        }
    }
    while let Some(a) = it.next() {
        let b = bytes(a);
        if b == b"--" {
            v.extend(it.cloned().map(Word::Name));
            break;
        }
        if let Some(long) = b.strip_prefix(b"--") {
            let eq = memchr::memchr(b'=', long);
            let typed = String::from_utf8_lossy(&long[..eq.unwrap_or(long.len())]); // lint: allow(lossy) looked up, display only
            let (name, kind) = match table.lookup_long(&typed) {
                LongMatch::Found(n, k) => (n, k),
                _ => return Err(UsageError::new(format!("unrecognized option '--{typed}'"))),
            };
            let value = match eq {
                Some(i) => Some(os_from_bytes(&long[i + 1..])),
                None if kind == ValueKind::Required => {
                    Some(it.next().cloned().ok_or_else(|| {
                        UsageError::new(format!("option '--{name}' requires an argument"))
                    })?)
                }
                None => None,
            };
            let name = ALIASES
                .iter()
                .find(|(_, a)| *a == name)
                .map_or(name, |(l, _)| (*l).to_string());
            v.push(Word::Option(name, value));
            continue;
        }
        if b.len() < 2 || b[0] != b'-' {
            v.push(Word::Name(a.clone()));
            continue;
        }
        let mut k = 1;
        while k < b.len() {
            let c = b[k] as char;
            k += 1;
            let value = match table.short(c) {
                None => return Err(UsageError::new(format!("invalid option -- '{c}'"))),
                Some(ValueKind::Required) if k < b.len() => {
                    let rest = os_from_bytes(&b[k..]);
                    k = b.len();
                    Some(rest)
                }
                Some(ValueKind::Required) => {
                    Some(it.next().cloned().ok_or_else(|| missing(&c.to_string()))?)
                }
                Some(_) => None,
            };
            v.push(Word::Option(long_of(c).into(), value));
        }
    }
    Ok(v)
}

/// The long name of a letter.
fn long_of(c: char) -> &'static str {
    let plain = FLAGS.iter().map(|(l, s, _)| (*l, *s));
    plain
        .chain(VALUES.iter().map(|(l, s, _, _)| (*l, *s)))
        .chain(IGNORED)
        .chain(REFUSED)
        .chain(REFUSED_WITH)
        .find(|(_, s)| *s == Some(c))
        .map_or(if c == '?' { "help" } else { "o" }, |(l, _)| l)
}

/// The settings that work on the names after them.
struct Matching {
    wildcards: Option<bool>,
    anchored: Option<bool>,
    ignore_case: bool,
    match_slash: bool,
    recursion: bool,
    list: ListRule,
}

impl Matching {
    fn names(&self) -> Rule {
        Rule {
            wildcards: self.wildcards == Some(true),
            anchored: self.anchored.unwrap_or(true),
            ignore_case: self.ignore_case,
            match_slash: self.match_slash,
            below: self.recursion,
        }
    }

    fn excludes(&self) -> Rule {
        Rule {
            wildcards: self.wildcards != Some(false),
            anchored: self.anchored == Some(true),
            ..self.names()
        }
    }
}

fn number(v: &OsStr) -> Option<u64> {
    let s = v.to_str()?;
    (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
}

fn who(v: &OsStr) -> Result<Who, UsageError> {
    let s = v
        .to_str()
        .ok_or_else(|| fatal(format!("{}: Invalid owner or group ID", show(v))))?;
    let id = |s: &str| {
        number(OsStr::new(s))
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| {
                fatal(format!(
                    "{}: Invalid owner or group ID",
                    colon(s.as_bytes())
                ))
            })
    };
    if let Some((name, num)) = s.split_once(':') {
        return Ok(Who {
            name: (!name.is_empty()).then(|| name.to_string()),
            id: Some(id(num)?),
        });
    }
    if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) {
        return Ok(Who {
            name: None,
            id: Some(id(s)?),
        });
    }
    Ok(Who {
        name: Some(s.to_string()),
        id: None,
    })
}

/// Reads the command line. `names` is how the words of a list are read, too.
pub fn parse(table: &OptTable, c: &ParseCtx) -> Result<TarArgs, UsageError> {
    let mut mode: Option<Mode> = None;
    let mut files: Vec<OsString> = Vec::new();
    let mut auto = false;
    let mut small_o = false;
    let mut compress: Option<Method> = None;
    let mut old: Option<Old> = None;
    let mut force_local = false;
    let mut m = Matching {
        wildcards: None,
        anchored: None,
        ignore_case: false,
        match_slash: true,
        recursion: true,
        list: ListRule {
            null: false,
            unquote: true,
            verbatim: false,
        },
    };
    let mut a = TarArgs {
        usage: false,
        mode: Mode::List,
        file: "-".into(),
        file_given: false,
        items: Vec::new(),
        wild_hint: false,
        format: Format::Gnu,
        method: None,
        verbose: 0,
        sort: false,
        owner: Who::default(),
        group: Who::default(),
        mtime: None,
        mtime_text: None,
        clamp: false,
        change_mode: None,
        numeric: false,
        dereference: false,
        hard_dereference: false,
        absolute: false,
        same_owner: None,
        same_mode: None,
        old: Old::Replace,
        touch: false,
        strip: 0,
        to_stdout: false,
        totals: false,
        ignore_zeros: false,
        blocking: 20,
        one_file_system: false,
        ignore_failed_read: false,
        show_transformed: false,
        full_time: false,
        // what GNU tar tells only when asked
        quiet: BTreeSet::from(["missing-zero-blocks"]),
        tz: c.tz(),
        stdin_tty: c.stdin_tty,
        stdout_tty: c.stdout_tty,
    };
    for w in words(&c.args, table)? {
        let (name, value) = match w {
            Word::Name(n) => {
                a.items.push(Item::Name(name_item(&n, &m)));
                continue;
            }
            Word::Option(n, v) => (n, v),
        };
        let v = value.unwrap_or_default();
        let action = match name.as_str() {
            "create" => Some(Mode::Create),
            "extract" => Some(Mode::Extract),
            "list" => Some(Mode::List),
            "append" => Some(Mode::Append),
            "update" => Some(Mode::Update),
            _ => None,
        };
        if let Some(x) = action {
            if mode.is_some_and(|m| m != x) {
                return Err(usage(
                    "You may not specify more than one '-Acdtrux', '--delete' or  '--test-label' \
                     option",
                ));
            }
            mode = Some(x);
            continue;
        }
        let keep = match name.as_str() {
            "keep-old-files" => Some(Old::Keep),
            "skip-old-files" => Some(Old::Skip),
            "keep-newer-files" => Some(Old::Newer),
            "overwrite" => Some(Old::Overwrite),
            "unlink-first" => Some(Old::Unlink),
            "overwrite-dir" => Some(Old::Replace),
            _ => None,
        };
        if let Some(x) = keep {
            if let Some(o) = old.filter(|o| *o != x) {
                return Err(usage(format!(
                    "'{}' cannot be used with '{}'",
                    x.option(),
                    o.option()
                )));
            }
            old = Some(x);
            continue;
        }
        let method = match name.as_str() {
            "gzip" => Some(Method::Gzip),
            "bzip2" => Some(Method::Bzip2),
            "xz" => Some(Method::Xz),
            "zstd" => Some(Method::Zstd),
            _ => None,
        };
        if let Some(x) = method {
            if compress.is_some_and(|m| m != x) {
                return Err(usage("Conflicting compression options"));
            }
            compress = Some(x);
            continue;
        }
        match name.as_str() {
            "file" => files.push(v),
            "verbose" => a.verbose = a.verbose.saturating_add(1),
            "directory" => a.items.push(Item::Chdir(v)),
            "files-from" => a.items.push(Item::List(v, m.list, m.names())),
            "add-file" => a.items.push(Item::Name(name_item(&v, &m))),
            "exclude" => a.items.push(Item::Exclude(Pattern {
                text: bytes(&v).to_vec(),
                rule: m.excludes(),
            })),
            "exclude-from" => a.items.push(Item::ExcludeFrom(v, m.excludes())),
            "exclude-vcs" => a.items.push(Item::Vcs),
            "exclude-backups" => a.items.push(Item::Backups),
            n if POSITIONAL.contains(&n) => {
                match n {
                    "null" | "no-null" => {
                        m.list.null = n == "null";
                        m.list.verbatim = m.list.null;
                    }
                    "unquote" => m.list.unquote = true,
                    "no-unquote" => m.list.unquote = false,
                    "verbatim-files-from" => m.list.verbatim = true,
                    "no-verbatim-files-from" => m.list.verbatim = false,
                    "recursion" => m.recursion = true,
                    "no-recursion" => m.recursion = false,
                    "anchored" => m.anchored = Some(true),
                    "no-anchored" => m.anchored = Some(false),
                    "ignore-case" => m.ignore_case = true,
                    "no-ignore-case" => m.ignore_case = false,
                    "wildcards" => m.wildcards = Some(true),
                    "no-wildcards" => m.wildcards = Some(false),
                    "wildcards-match-slash" => m.match_slash = true,
                    _ => m.match_slash = false,
                }
                a.items.push(Item::Setting(name));
            }
            "strip-components" => {
                a.strip = number(&v)
                    .and_then(|n| usize::try_from(n).ok())
                    .ok_or_else(|| usage(format!("{}: Invalid number of elements", show(&v))))?;
            }
            "format" => {
                a.format = match bytes(&v) {
                    b"gnu" => Format::Gnu,
                    b"ustar" => Format::Ustar,
                    b"pax" | b"posix" => Format::Pax,
                    b"v7" | b"oldgnu" => {
                        return Err(
                            UsageError::unsupported(&format!("--format={}", show(&v))).with_code(2)
                        );
                    }
                    _ => return Err(usage(format!("{}: Invalid archive format", show(&v)))),
                }
            }
            "posix" => a.format = Format::Pax,
            "owner" => a.owner = who(&v)?,
            "group" => a.group = who(&v)?,
            "mtime" => {
                let b = bytes(&v);
                if b.starts_with(b"/") || b.starts_with(b".") {
                    a.mtime = Some(When::Of(v));
                    a.mtime_text = None;
                } else {
                    let t = v
                        .to_str()
                        .and_then(|s| parse_gnu_date_zoned(s, c.now(), c.tz()).ok())
                        .ok_or_else(|| fatal(format!("--mtime: invalid date {}", quoted(b))))?;
                    a.mtime = Some(When::At(Stamp {
                        secs: t.secs,
                        nanos: t.nanos,
                    }));
                    a.mtime_text = v.into_string().ok();
                }
            }
            "clamp-mtime" => a.clamp = true,
            "mode" => {
                let s = v.to_str().filter(|s| parse_gnu_mode(s, 0, 0).is_ok());
                let s = s.ok_or_else(|| fatal("Invalid mode given on option"))?;
                a.change_mode = Some(s.to_string());
            }
            "sort" => match bytes(&v) {
                b"none" => a.sort = false,
                b"name" => a.sort = true,
                b"inode" => return Err(UsageError::unsupported("--sort=inode").with_code(2)),
                b => {
                    let t = format!(
                        "invalid argument {} for {}\nValid arguments are:\n  - {}\n  - {}\n  - {}",
                        quoted(b),
                        quoted(b"--sort"),
                        quoted(b"none"),
                        quoted(b"name"),
                        quoted(b"inode")
                    );
                    return Err(UsageError::raw(format!("tar: {t}\n"), 2));
                }
            },
            "blocking-factor" => {
                a.blocking = number(&v)
                    .filter(|n| (1..=1 << 22).contains(n))
                    .ok_or_else(|| usage(format!("{}: Invalid blocking factor", show(&v))))?;
            }
            "record-size" => {
                let n = record_size(&v)
                    .filter(|n| *n <= 1 << 31)
                    .ok_or_else(|| usage(format!("{}: Invalid record size", show(&v))))?;
                if n == 0 || n % 512 != 0 {
                    return Err(usage("Record size must be a multiple of 512."));
                }
                a.blocking = n / 512;
            }
            "warning" => warning(&v, &mut a.quiet)?,
            "totals" => {
                if !v.is_empty() {
                    return Err(UsageError::unsupported("--totals=SIGNAL").with_code(2));
                }
                a.totals = true;
            }
            "touch" => a.touch = true,
            "to-stdout" => a.to_stdout = true,
            "same-owner" => a.same_owner = Some(true),
            "no-same-owner" => a.same_owner = Some(false),
            "numeric-owner" => a.numeric = true,
            "preserve-permissions" => a.same_mode = Some(true),
            "no-same-permissions" => a.same_mode = Some(false),
            "auto-compress" => auto = true,
            "no-auto-compress" => auto = false,
            "one-file-system" => a.one_file_system = true,
            "absolute-names" => a.absolute = true,
            "dereference" => a.dereference = true,
            "hard-dereference" => a.hard_dereference = true,
            "ignore-failed-read" => a.ignore_failed_read = true,
            "ignore-zeros" => a.ignore_zeros = true,
            "utc" => a.tz = Tz::utc(),
            "full-time" => a.full_time = true,
            "show-transformed-names" => a.show_transformed = true,
            "usage" => {
                a.usage = true;
                return Ok(a);
            }
            "o" => small_o = true,
            "force-local" => force_local = true,
            n if IGNORED.iter().any(|(i, _)| *i == n) => {}
            n => return Err(UsageError::unsupported(&format!("--{n}")).with_code(2)),
        }
    }
    if c.options_cut {
        return Ok(a);
    }
    let Some(mode) = mode else {
        return Err(usage(
            "You must specify one of the '-Acdtrux', '--delete' or '--test-label' options",
        ));
    };
    a.mode = mode;
    a.old = old.unwrap_or_default();
    if small_o {
        if mode == Mode::Create {
            return Err(UsageError::unsupported("-o").with_code(2));
        }
        a.same_owner = Some(false);
    }
    a.file_given = !files.is_empty();
    match files.len() {
        0 => {
            if let Some(t) = c.env.get(OsStr::new("TAPE")) {
                a.file = t.clone();
            }
        }
        1 => a.file = files.remove(0),
        _ => return Err(usage("Multiple archive files require '-M' option")),
    }
    let remote = memchr::memchr(b':', bytes(&a.file))
        .is_some_and(|i| i > 0 && !bytes(&a.file)[..i].contains(&b'/'));
    if remote && !force_local && !cfg!(windows) {
        return Err(usage(format!(
            "{}: archives on other computers are not supported by gvnix yet; for a file with a \
             colon in its name use --force-local",
            show(&a.file)
        )));
    }
    let writes = matches!(mode, Mode::Append | Mode::Update);
    if writes && compress.is_some() {
        return Err(usage("Cannot update compressed archives"));
    }
    if a.clamp && a.mtime.is_none() {
        return Err(usage("--clamp-mtime needs a date specified using --mtime"));
    }
    let some = a
        .items
        .iter()
        .any(|i| matches!(i, Item::Name(_) | Item::List(..)));
    if mode == Mode::Create && !some {
        return Err(usage("Cowardly refusing to create an empty archive"));
    }
    let lists = a.items.iter().find_map(|i| match i {
        Item::List(f, ..) if f == "-" => Some("-T"),
        Item::ExcludeFrom(f, _) if f == "-" => Some("-X"),
        _ => None,
    });
    if let Some(o) = lists.filter(|_| a.is_stdio() && mode != Mode::Create) {
        return Err(usage(format!(
            "Options '-f' and '{o}' both want standard input"
        )));
    }
    if writes && a.is_stdio() {
        return Err(usage("Options '-Aru' are incompatible with '-f -'"));
    }
    if mode == Mode::Create && auto && !a.is_stdio() {
        // the ending wins over an option, as in GNU tar
        compress = match Method::of_name(bytes(&a.file)) {
            Ok(m) => m.or(compress),
            Err(n) => return Err(UsageError::unsupported(&format!("--{n}")).with_code(2)),
        };
    }
    a.method = compress;
    a.wild_hint = m.wildcards.is_none();
    Ok(a)
}

/// A name with its slashes at the end cut off and its escapes resolved.
fn name_item(n: &OsStr, m: &Matching) -> Pattern {
    Pattern {
        text: clean(bytes(n), m.list.unquote),
        rule: m.names(),
    }
}

/// A name as GNU keeps it.
pub fn clean(n: &[u8], escapes: bool) -> Vec<u8> {
    let n = super::names::no_slashes(n);
    if escapes { unquote(n) } else { n.to_vec() }
}

fn record_size(v: &OsStr) -> Option<u64> {
    let s = v.to_str()?;
    let digits = s.bytes().take_while(u8::is_ascii_digit).count();
    let n = number(OsStr::new(&s[..digits]))?;
    n.checked_mul(match &s[digits..] {
        "" | "c" => 1,
        "b" => 512,
        "B" | "k" | "K" => 1 << 10,
        "M" | "m" => 1 << 20,
        "G" | "g" => 1 << 30,
        "w" => 2,
        _ => return None,
    })
}

fn warning(v: &OsStr, quiet: &mut BTreeSet<&'static str>) -> Result<(), UsageError> {
    let s = v.to_str().unwrap_or_default();
    match s {
        "all" => {
            quiet.clear();
            return Ok(());
        }
        "none" | "no-all" => {
            quiet.extend(WARNINGS);
            return Ok(());
        }
        _ => {}
    }
    let (off, word) = match s.strip_prefix("no-") {
        Some(w) => (true, w),
        None => (false, s),
    };
    if let Some(w) = WARNINGS.iter().find(|w| **w == word) {
        if off {
            quiet.insert(w);
        } else {
            quiet.remove(w);
        }
        return Ok(());
    }
    let mut t = format!(
        "invalid argument {} for {}\nValid arguments are:",
        quoted(bytes(v)),
        quoted(b"--warning")
    );
    for w in WARNINGS {
        t.push_str(&format!("\n  - {}", quoted(w.as_bytes())));
    }
    Err(UsageError::raw(format!("tar: {t}\n"), 2))
}

/// Is this line of a list one of the options of tar, with a value where it needs one? Then it is
/// not passed over.
pub fn known_option(words: &[&[u8]]) -> bool {
    let Some(first) = words.first() else {
        return false;
    };
    let option = String::from_utf8_lossy(first); // lint: allow(lossy) compared with the options
    let (name, value) = match option.split_once('=') {
        Some((n, _)) => (n, true),
        None => (&*option, words.len() > 1),
    };
    command("tar", "").get_arguments().any(|a| {
        let named = match name.strip_prefix("--") {
            Some(l) => {
                a.get_long() == Some(l) || a.get_all_aliases().is_some_and(|v| v.contains(&l))
            }
            None => a.get_short() == name.chars().nth(1),
        };
        named && (value || !a.get_action().takes_values())
    })
}

/// The options that a list (`-T`) may have on its lines.
pub fn list_line(words: &[&[u8]], rule: Rule) -> Option<Item> {
    let (opt, value) = match words {
        [o, v] => (*o, *v),
        [one] => {
            let cut = memchr::memchr(b'=', one).map(|i| (&one[..i], &one[i + 1..]));
            match cut {
                Some(x) => x,
                None if one.starts_with(b"-C") => (&one[..2], &one[2..]),
                None => return None,
            }
        }
        _ => return None,
    };
    if value.is_empty() {
        return None;
    }
    match opt {
        b"-C" | b"--directory" => Some(Item::Chdir(os_from_bytes(value))),
        b"--exclude" => Some(Item::Exclude(Pattern {
            text: value.to_vec(),
            rule: Rule {
                wildcards: true,
                anchored: false,
                ..rule
            },
        })),
        b"--add-file" => Some(Item::Name(Pattern {
            text: value.to_vec(),
            rule,
        })),
        _ => None,
    }
}
