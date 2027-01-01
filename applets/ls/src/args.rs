//! Arguments. `command()` starts from upstream `uu_app()` (UPSTREAM.md), with GNU's
//! `long_options` order (ls.c 9.4). `parse()` replays the options in command-line order,
//! as GNU's `decode_switches` does, because several of them overwrite each other (`-1`
//! after `-l` changes nothing; the last of `-l`/`-C`/`-1` wins; `-u`/`-c`/`--time`).

use crate::colors::{self, Colors};
use gvnix_applet_api::prelude::*;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hidden {
    /// Entries starting with `.` are skipped.
    Default,
    /// `-A`: all but `.` and `..`.
    AlmostAll,
    /// `-a`: everything, `.` and `..` included.
    All,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Long,
    OnePerLine,
    /// `-C`: columns.
    Columns,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortBy {
    Name,
    None,
    Size,
    Time,
    Extension,
    Version,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeField {
    Mtime,
    Atime,
    Ctime,
    Btime,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Indicator {
    None,
    /// `-p`: `/` after directories.
    Slash,
    /// `--file-type`: like `-F` without `*`.
    FileType,
    /// `-F`.
    Classify,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deref {
    Never,
    /// `-H`
    CommandLine,
    /// The default without `-l`/`-d`/`-F`: a command-line symlink to a directory.
    CommandLineSymlinkToDir,
    /// `-L`
    Always,
}

/// GNU quoting styles for file names (quotearg.c).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quoting {
    Literal,
    Shell,
    ShellAlways,
    ShellEscape,
    ShellEscapeAlways,
    C,
    CMaybe,
    Escape,
    Locale,
    CLocale,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TimeStyle {
    /// strftime formats for (old, recent) files.
    Format(String, String),
}

#[derive(Clone, Debug)]
pub struct LsArgs {
    /// As given; empty means `.`.
    pub operands: Vec<OsString>,
    pub hidden: Hidden,
    pub directory: bool,
    pub format: Format,
    pub owner: bool,
    pub group: bool,
    pub numeric: bool,
    /// `-h` (1024) or `--si` (1000).
    pub human: Option<bool>,
    pub size: bool,
    pub inode: bool,
    pub sort: SortBy,
    pub reverse: bool,
    pub recursive: bool,
    pub indicator: Indicator,
    pub deref: Deref,
    pub time: TimeField,
    /// `--color`, and the environment allows it: then `colors` is what it says (GNU's own
    /// colours otherwise, for a query that asks for `color_key`).
    pub color: bool,
    pub colors: Arc<Colors>,
    /// `--icons` (gvnix's own): which characters, when they are shown.
    pub icons: Option<crate::icons::Set>,
    /// Used with `-l` only.
    pub time_style: TimeStyle,
    pub dirs_first: bool,
    pub quoting: Quoting,
    /// The character set names are quoted in (api-0.71).
    pub codeset: gvnix_applet_api::locale::Codeset,
    /// `-q`: non-printable characters as `?`.
    pub hide_control: bool,
    /// Output width; 0 is no limit.
    pub width: usize,
    pub tabsize: usize,
    /// Whether stdout was a terminal when the options were decided (`-F=auto`, defaults).
    pub tty: bool,
    /// `TZ` for `-l` dates (fixed offsets only in the pilot; anything else is UTC).
    pub tz: Tz,
    /// GNU's non-fatal complaints about the environment (`ignoring invalid width …`),
    /// printed when the listing starts.
    pub warnings: Vec<String>,
    /// The command-line operands that are listed as their own directories, whose columns
    /// GNU still counts in the file group's widths (see `Gobbled`). Filled by `run()`
    /// before it emits a row, read by the text formatter when it renders the file group.
    pub gobbled: Gobbled,
}

/// An operand that is not part of the file group: it is a directory, and is listed later
/// as its own group (`extract_dirs_from_files`, ls.c:3741). Only its stat and the names
/// are needed: it is not printed in that group.
#[derive(Clone, Debug)]
pub struct Deferred {
    /// The stat `gobble_file` took for the operand. A directory: never a device.
    pub meta: FileMeta,
    /// The owner and group names as a row of this applet carries them, that is `None`
    /// when the listing shows numbers (`-n`) or the name cannot be looked up.
    pub owner: Option<String>,
    pub group: Option<String>,
}

/// The file group's widths are the maximum over **every** command-line operand.
///
/// GNU's `gobble_file` (ls.c 9.4:3615-3685) widens each column it pads — the inode, the
/// block count, the link count, the owner and group names, the size (or `major, minor`) —
/// for every operand given on the command line. `extract_dirs_from_files` (ls.c:3741) then
/// moves the operands that are directories out of the file group, to be listed later,
/// and does not undo the widening: only `clear_files` (ls.c:3255-3269) does, and it runs
/// per directory listing (ls.c:3026), never before the file group. So `ls -l d/f d` pads
/// the file `d/f` to a 4-column size field (a directory is 4096), while `d`'s own listing
/// pads its entries to 1.
///
/// Those operands produce no rows of the group their widths are counted in, so the widths
/// belong to the invocation and not to a row: `run()` stats every operand before it emits
/// any row and leaves them here for the text formatter — the pattern `wc` uses for its own
/// column widths (`applets/wc/src/args.rs:86`, `TextWidth`).
#[derive(Clone, Debug, Default)]
pub struct Gobbled(Arc<Mutex<Vec<Deferred>>>);

impl Gobbled {
    pub fn add(&self, d: Deferred) {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).push(d);
    }

    /// What was counted, for the text formatter. Empty while `run()` has not decided:
    /// a listing that is one directory's own needs no widening (`clear_files` runs first).
    pub fn deferred(&self) -> Vec<Deferred> {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }
}

impl LsArgs {
    pub fn long(&self) -> bool {
        self.format == Format::Long
    }
}

const TIME_ARGS: &[(&str, TimeField)] = &[
    ("atime", TimeField::Atime),
    ("access", TimeField::Atime),
    ("use", TimeField::Atime),
    ("ctime", TimeField::Ctime),
    ("status", TimeField::Ctime),
    ("mtime", TimeField::Mtime),
    ("modification", TimeField::Mtime),
    ("birth", TimeField::Btime),
    ("creation", TimeField::Btime),
];

const SORT_ARGS: &[(&str, Option<SortBy>)] = &[
    ("none", Some(SortBy::None)),
    ("time", Some(SortBy::Time)),
    ("size", Some(SortBy::Size)),
    ("extension", Some(SortBy::Extension)),
    ("version", Some(SortBy::Version)),
    // GNU 9.4 has `width`; not in this pilot's scope
    ("width", None),
];

const QUOTING_ARGS: &[(&str, Quoting)] = &[
    ("literal", Quoting::Literal),
    ("shell", Quoting::Shell),
    ("shell-always", Quoting::ShellAlways),
    ("shell-escape", Quoting::ShellEscape),
    ("shell-escape-always", Quoting::ShellEscapeAlways),
    ("c", Quoting::C),
    ("c-maybe", Quoting::CMaybe),
    ("escape", Quoting::Escape),
    ("locale", Quoting::Locale),
    ("clocale", Quoting::CLocale),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum When {
    Always,
    Never,
    Auto,
}

const WHEN_ARGS: &[(&str, When)] = &[
    ("always", When::Always),
    ("yes", When::Always),
    ("force", When::Always),
    ("never", When::Never),
    ("no", When::Never),
    ("none", When::Never),
    ("auto", When::Auto),
    ("tty", When::Auto),
    ("if-tty", When::Auto),
];

const TIME_STYLE_ARGS: &[(&str, u8)] =
    &[("full-iso", 0), ("long-iso", 1), ("iso", 2), ("locale", 3)];

/// gnulib `argmatch`: an exact match, or an unambiguous prefix (several prefixes that
/// name the same value are not ambiguous).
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

/// `invalid argument ‘x’ for ‘--opt’` + "Valid arguments are:" (one line per value), as
/// `argmatch_die` prints them; status 1 (`usage (EXIT_FAILURE)`).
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
    UsageError::new(m).with_code(1)
}

fn xargmatch<T: Copy + PartialEq>(
    opt: &str,
    arg: &str,
    table: &[(&str, T)],
) -> Result<T, UsageError> {
    argmatch(arg, table).map_err(|amb| argmatch_error(opt, arg, amb, table))
}

/// `decode_line_length`: a number; too large is 0 (no limit); anything else is invalid.
fn line_length(s: &str) -> Option<usize> {
    let t = s.trim_start();
    let (digits, radix) = if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        (h, 16)
    } else if t.len() > 1 && t.starts_with('0') {
        (&t[1..], 8)
    } else {
        (t, 10)
    };
    if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
        return None;
    }
    Some(u64::from_str_radix(digits, radix).map_or(0, |v| usize::try_from(v).unwrap_or(0)))
}

fn flag(
    id: &'static str,
    short: Option<char>,
    long: Option<&'static str>,
    help: &'static str,
) -> Arg {
    let mut a = Arg::new(id).help(help).action(ArgAction::SetTrue);
    if let Some(s) = short {
        a = a.short(s);
    }
    if let Some(l) = long {
        a = a.long(l);
    }
    a
}

fn valued(id: &'static str, short: Option<char>, long: &'static str, help: &'static str) -> Arg {
    // getopt's required argument: the next word, whatever it starts with (`-w -1`)
    let mut a = Arg::new(id)
        .long(long)
        .help(help)
        .action(ArgAction::Append)
        .allow_hyphen_values(true)
        .value_parser(value_parser!(OsString));
    if let Some(s) = short {
        a = a.short(s);
    }
    a
}

fn optional(id: &'static str, short: Option<char>, long: &'static str, help: &'static str) -> Arg {
    let mut a = Arg::new(id)
        .long(long)
        .help(help)
        .action(ArgAction::Append)
        .num_args(0..=1)
        .require_equals(true)
        .default_missing_value("")
        .value_parser(value_parser!(OsString));
    if let Some(s) = short {
        a = a.short(s);
    }
    a
}

/// Options in GNU's `long_options` order, then the short-only ones.
pub fn command() -> clap::Command {
    clap::Command::new("ls")
        .version(<crate::Ls as AppletImpl>::META.version)
        .about("List information about the FILEs (the current directory by default).")
        .override_usage("ls [OPTION]... [FILE]...")
        .infer_long_args(true)
        .args_override_self(true)
        // `-h` is --human-readable; GNU ls has no `-V`
        .disable_help_flag(true)
        .disable_version_flag(true)
        .arg(flag("all", Some('a'), Some("all"), "do not ignore entries starting with ."))
        .arg(flag("escape", Some('b'), Some("escape"), "print C-style escapes for nongraphic characters"))
        .arg(flag("directory", Some('d'), Some("directory"), "list directories themselves, not their contents"))
        .arg(flag("dired", Some('D'), Some("dired"), "generate output designed for Emacs' dired mode"))
        .arg(flag("full-time", None, Some("full-time"), "like -l --time-style=full-iso"))
        .arg(flag("group-directories-first", None, Some("group-directories-first"), "group directories before files"))
        .arg(flag("human-readable", Some('h'), Some("human-readable"), "with -l and -s, print sizes like 1K 234M 2G etc."))
        .arg(flag("inode", Some('i'), Some("inode"), "print the index number of each file"))
        .arg(flag("kibibytes", Some('k'), Some("kibibytes"), "default to 1024-byte blocks for file system usage"))
        .arg(flag("numeric-uid-gid", Some('n'), Some("numeric-uid-gid"), "like -l, but list numeric user and group IDs"))
        .arg(flag("no-group", Some('G'), Some("no-group"), "in a long listing, don't print group names"))
        .arg(flag("hide-control-chars", Some('q'), Some("hide-control-chars"), "print ? instead of nongraphic characters"))
        .arg(flag("reverse", Some('r'), Some("reverse"), "reverse order while sorting"))
        .arg(flag("size", Some('s'), Some("size"), "print the allocated size of each file, in blocks"))
        .arg(valued("width", Some('w'), "width", "set output width to COLS.  0 means no limit"))
        .arg(flag("almost-all", Some('A'), Some("almost-all"), "do not list implied . and .."))
        .arg(flag("ignore-backups", Some('B'), Some("ignore-backups"), "do not list implied entries ending with ~"))
        .arg(optional("classify", Some('F'), "classify", "append indicator (one of */=>@|) to entries WHEN"))
        .arg(flag("file-type", None, Some("file-type"), "likewise, except do not append '*'"))
        .arg(flag("si", None, Some("si"), "likewise, but use powers of 1000 not 1024"))
        .arg(flag("dereference-command-line", Some('H'), Some("dereference-command-line"), "follow symbolic links listed on the command line"))
        .arg(flag(
            "dereference-command-line-symlink-to-dir",
            None,
            Some("dereference-command-line-symlink-to-dir"),
            "follow each command line symbolic link that points to a directory",
        ))
        .arg(valued("hide", None, "hide", "do not list implied entries matching shell PATTERN"))
        .arg(valued("ignore", Some('I'), "ignore", "do not list implied entries matching shell PATTERN"))
        .arg(valued("indicator-style", None, "indicator-style", "append indicator with style WORD to entry names"))
        .arg(flag("dereference", Some('L'), Some("dereference"), "show information for the file a symbolic link references"))
        .arg(flag("literal", Some('N'), Some("literal"), "print entry names without quoting"))
        .arg(flag("quote-name", Some('Q'), Some("quote-name"), "enclose entry names in double quotes"))
        .arg(valued("quoting-style", None, "quoting-style", "use quoting style WORD for entry names"))
        .arg(flag("recursive", Some('R'), Some("recursive"), "list subdirectories recursively"))
        .arg(valued("format", None, "format", "across -x, commas -m, horizontal -x, long -l, single-column -1, verbose -l, vertical -C"))
        .arg(flag("show-control-chars", None, Some("show-control-chars"), "show nongraphic characters as-is"))
        .arg(valued("sort", None, "sort", "sort by WORD instead of name: none (-U), size (-S), time (-t), version (-v), extension (-X)"))
        .arg(valued("tabsize", Some('T'), "tabsize", "assume tab stops at each COLS instead of 8"))
        .arg(valued("time", None, "time", "select which timestamp used to display or sort"))
        .arg(valued("time-style", None, "time-style", "time/date format with -l"))
        .arg(flag("zero", None, Some("zero"), "end each output line with NUL, not newline"))
        .arg(optional("color", None, "color", "color the output WHEN"))
        .arg(optional("icons", None, "icons", "show an icon before each name WHEN (gvnix; needs a Nerd Font, or GVNIX_ICONS=emoji)"))
        .arg(optional("hyperlink", None, "hyperlink", "hyperlink file names WHEN"))
        .arg(valued("block-size", None, "block-size", "with -l, scale sizes by SIZE when printing them"))
        .arg(flag("context", Some('Z'), Some("context"), "print any security context of each file"))
        .arg(flag("author", None, Some("author"), "with -l, print the author of each file"))
        .arg(flag("c", Some('c'), None, "with -lt: sort by, and show, ctime; with -l: show ctime and sort by name; otherwise: sort by ctime, newest first"))
        .arg(flag("f", Some('f'), None, "list all entries in directory order"))
        .arg(flag("g", Some('g'), None, "like -l, but do not list owner"))
        .arg(flag("l", Some('l'), None, "use a long listing format"))
        .arg(flag("m", Some('m'), None, "fill width with a comma separated list of entries"))
        .arg(flag("o", Some('o'), None, "like -l, but do not list group information"))
        .arg(flag("p", Some('p'), None, "append / indicator to directories"))
        .arg(flag("t", Some('t'), None, "sort by time, newest first; see --time"))
        .arg(flag("u", Some('u'), None, "with -lt: sort by, and show, access time; with -l: show access time and sort by name; otherwise: sort by access time, newest first"))
        .arg(flag("v", Some('v'), None, "natural sort of (version) numbers within text"))
        .arg(flag("x", Some('x'), None, "list entries by lines instead of by columns"))
        .arg(flag("C", Some('C'), None, "list entries by columns"))
        .arg(flag("S", Some('S'), None, "sort by file size, largest first"))
        .arg(flag("U", Some('U'), None, "do not sort; list entries in directory order"))
        .arg(flag("X", Some('X'), None, "sort alphabetically by entry extension"))
        .arg(flag("one", Some('1'), None, "list one file per line"))
        .arg(
            Arg::new("help")
                .long("help")
                .action(ArgAction::Help)
                .help("display this help and exit"),
        )
        .arg(
            Arg::new("version")
                .long("version")
                .action(ArgAction::Version)
                .help("output version information and exit"),
        )
        .arg(
            Arg::new("operands")
                .num_args(0..)
                .value_parser(value_parser!(OsString)),
        )
}

/// Options that are out of the pilot's scope (spec card §3), and GNU ones the card does
/// not list: refused, never half done.
const UNSUPPORTED: &[(&str, &str)] = &[
    ("dired", "-D"),
    ("kibibytes", "-k"),
    ("ignore-backups", "-B"),
    ("hide", "--hide"),
    ("ignore", "-I"),
    ("indicator-style", "--indicator-style"),
    ("format", "--format"),
    ("hyperlink", "--hyperlink"),
    ("block-size", "--block-size"),
    ("context", "-Z"),
    ("author", "--author"),
    ("zero", "--zero"),
    ("m", "-m"),
    ("x", "-x"),
];

fn os(v: &OsString) -> String {
    v.to_string_lossy().into_owned() // lint: allow(lossy) option values are text
}

/// The environment the options' defaults depend on (`QUOTING_STYLE`, `TIME_STYLE`,
/// `COLUMNS`, `TABSIZE`, and whether stdout is a terminal).
#[derive(Clone, Debug, Default)]
pub struct Env {
    pub tty: bool,
    /// The terminal's columns when stdout is one and its width is set (api-0.129): GNU `ls`
    /// takes it before `COLUMNS` (`ioctl (STDOUT_FILENO, TIOCGWINSZ)`, `0 < ws_col`).
    pub term_cols: Option<u16>,
    pub quoting_style: Option<String>,
    pub time_style: Option<String>,
    pub columns: Option<String>,
    pub tabsize: Option<String>,
    /// `LS_COLORS`, `TERM` and `COLORTERM`, as bytes.
    pub ls_colors: Option<OsString>,
    pub term: Option<OsString>,
    pub colorterm: Option<OsString>,
    /// `GVNIX_ICONS`: the characters of `--icons`.
    pub icons: Option<String>,
    /// `LC_ALL`/`LC_CTYPE`/`LANG`'s character set, for quoting (api-0.71); `None` in unit
    /// tests is UTF-8, as the goldens are recorded.
    pub codeset: Option<gvnix_applet_api::locale::Codeset>,
    /// Values of the short options `-w`/`-T` as getopt sees them (`-w=40` is `=40`; clap
    /// drops the `=`).
    pub short_raw: Vec<(char, String)>,
}

/// getopt's view of short options with a required value, from the raw arguments.
fn short_values(args: &[OsString]) -> Vec<(char, String)> {
    let mut out = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let Some(a) = a.to_str() else { continue };
        if a == "--" {
            break;
        }
        if a.starts_with("--") || !a.starts_with('-') || a.len() < 2 {
            continue;
        }
        let body = &a[1..];
        for (i, c) in body.char_indices() {
            if matches!(c, 'w' | 'T' | 'I') {
                let rest = &body[i + c.len_utf8()..];
                let v = if rest.is_empty() {
                    it.next().and_then(|n| n.to_str()).unwrap_or("").to_string()
                } else {
                    rest.to_string()
                };
                out.push((c, v));
                break;
            }
        }
    }
    out
}

pub fn parse(m: &clap::ArgMatches, ctx: &ParseCtx) -> Result<LsArgs, UsageError> {
    let env = Env {
        tty: ctx.stdout_tty,
        term_cols: ctx.term_size.map(|(c, _)| c).filter(|&c| c > 0),
        quoting_style: ctx.env_str("QUOTING_STYLE"),
        time_style: ctx.env_str("TIME_STYLE"),
        columns: ctx.env_str("COLUMNS"),
        tabsize: ctx.env_str("TABSIZE"),
        ls_colors: ctx.env.get(std::ffi::OsStr::new("LS_COLORS")).cloned(),
        term: ctx.env.get(std::ffi::OsStr::new("TERM")).cloned(),
        colorterm: ctx.env.get(std::ffi::OsStr::new("COLORTERM")).cloned(),
        icons: ctx.env_str("GVNIX_ICONS"),
        codeset: Some(gvnix_applet_api::locale::Codeset::from_env(|k| {
            ctx.env.get(std::ffi::OsStr::new(k)).cloned()
        })),
        short_raw: short_values(&ctx.args),
    };
    parse_env(m, &env, ctx)
}

/// Options that take a value (the rest are flags).
const VALUED: &[&str] = &[
    "width",
    "classify",
    "hide",
    "ignore",
    "indicator-style",
    "quoting-style",
    "format",
    "sort",
    "tabsize",
    "time",
    "time-style",
    "color",
    "icons",
    "hyperlink",
    "block-size",
];

/// `ctx` is the stage's `ParseCtx` (the same one `parse()` got): `ctx.options_cut` says
/// the core's getopt check failed at the argument *after* these (api-0.80, 04 §2 "Value
/// errors before a later getopt error"), so this must answer what `ls.c` answers while
/// reading them — the checks *inside* its `getopt_long`
/// loop only (`ls.c:1916-2241`; the list with line numbers is in NOTES.md). Everything
/// `ls.c` checks after that loop is answered `Ok` here, so the core prints its own
/// getopt error; the `LsArgs` returned on a cut is dropped by the core
/// (`crates/gvnix-applet-api/src/registry.rs:225-231`). The pilot's refusals of out-of-
/// scope options are not checks `ls.c` makes in its loop (for `ls -x -T` the reference
/// prints glibc's `option requires an argument -- 'T'`), so a cut does not give one
/// either; without a cut nothing changes. `ctx.tz()` is the run's zone (api-0.92).
pub fn parse_env(m: &clap::ArgMatches, env: &Env, ctx: &ParseCtx) -> Result<LsArgs, UsageError> {
    let cut = ctx.options_cut;
    if !cut {
        for (id, name) in UNSUPPORTED {
            if m.get_flag_or_count(id) {
                return Err(UsageError::unsupported(name));
            }
        }
    }
    // the events, in command-line order
    let mut ev: Vec<(usize, &str, Option<String>)> = Vec::new();
    for id in m.ids() {
        let id = id.as_str();
        if id == "operands" || m.value_source(id) != Some(clap::parser::ValueSource::CommandLine) {
            continue;
        }
        let Some(idx) = m.indices_of(id) else {
            continue;
        };
        if VALUED.contains(&id) {
            let vals: Vec<String> = m
                .get_many::<OsString>(id)
                .map(|v| v.map(os).collect())
                .unwrap_or_default();
            for (i, v) in idx.zip(vals) {
                ev.push((i, id, Some(v)));
            }
        } else {
            for i in idx {
                ev.push((i, id, None));
            }
        }
    }
    ev.sort_by_key(|e| e.0);

    let mut hidden = Hidden::Default;
    let mut directory = false;
    let mut format: Option<Format> = None;
    let (mut owner, mut group, mut numeric) = (true, true, false);
    let mut human = None;
    let (mut size, mut inode) = (false, false);
    let mut sort: Option<SortBy> = None;
    let (mut reverse, mut recursive) = (false, false);
    let mut indicator = Indicator::None;
    let mut deref: Option<Deref> = None;
    let mut time = TimeField::Mtime;
    let mut time_style_opt: Option<String> = None;
    let mut dirs_first = false;
    let mut quoting: Option<Quoting> = None;
    let mut hide_control: Option<bool> = None;
    let mut width: Option<usize> = None;
    let mut tabsize: Option<usize> = None;
    let mut color = false;
    let mut icons = false;
    for (_, id, v) in &ev {
        let v = v.as_deref().unwrap_or("");
        // `-w=40`: getopt's value is `=40`
        let raw;
        let v = match *id {
            "width" | "tabsize" => {
                let c = if *id == "width" { 'w' } else { 'T' };
                let eq = format!("={v}");
                if env.short_raw.iter().any(|(k, r)| *k == c && *r == eq) {
                    raw = eq;
                    raw.as_str()
                } else {
                    v
                }
            }
            _ => v,
        };
        match *id {
            "all" => hidden = Hidden::All,
            "almost-all" => hidden = Hidden::AlmostAll,
            "c" => time = TimeField::Ctime,
            "u" => time = TimeField::Atime,
            "time" => time = xargmatch("--time", v, TIME_ARGS)?,
            "directory" => directory = true,
            "file-type" => indicator = Indicator::FileType,
            "p" => indicator = Indicator::Slash,
            "classify" => {
                let w = if v.is_empty() {
                    When::Always
                } else {
                    xargmatch("--classify", v, WHEN_ARGS)?
                };
                if w == When::Always || (w == When::Auto && env.tty) {
                    indicator = Indicator::Classify;
                }
            }
            "color" => {
                let w = if v.is_empty() {
                    When::Always
                } else {
                    xargmatch("--color", v, WHEN_ARGS)?
                };
                // `ls.c:2156-2160`: the value is refused inside the loop, so a bad one
                // is reported on a cut too (golden `ls-order-color-*`)
                color = w == When::Always || (w == When::Auto && env.tty);
            }
            "icons" => {
                let w = if v.is_empty() {
                    When::Always
                } else {
                    xargmatch("--icons", v, WHEN_ARGS)?
                };
                icons = w == When::Always || (w == When::Auto && env.tty && icons_drawn(env));
            }
            "g" => {
                format = Some(Format::Long);
                owner = false;
            }
            "o" => {
                format = Some(Format::Long);
                group = false;
            }
            "l" => format = Some(Format::Long),
            "numeric-uid-gid" => {
                numeric = true;
                format = Some(Format::Long);
            }
            "full-time" => {
                format = Some(Format::Long);
                time_style_opt = Some("full-iso".into());
            }
            "C" => format = Some(Format::Columns),
            "one" => {
                if format != Some(Format::Long) {
                    format = Some(Format::OnePerLine);
                }
            }
            "human-readable" => human = Some(false),
            "si" => human = Some(true),
            "inode" => inode = true,
            "size" => size = true,
            "reverse" => reverse = true,
            "recursive" => recursive = true,
            "t" => sort = Some(SortBy::Time),
            "S" => sort = Some(SortBy::Size),
            "U" => sort = Some(SortBy::None),
            "X" => sort = Some(SortBy::Extension),
            "v" => sort = Some(SortBy::Version),
            "sort" => match xargmatch("--sort", v, SORT_ARGS)? {
                Some(s) => sort = Some(s),
                None => return Err(UsageError::unsupported("--sort=width")),
            },
            "group-directories-first" => dirs_first = true,
            "dereference" => deref = Some(Deref::Always),
            "dereference-command-line" => deref = Some(Deref::CommandLine),
            "dereference-command-line-symlink-to-dir" => {
                deref = Some(Deref::CommandLineSymlinkToDir)
            }
            "literal" => quoting = Some(Quoting::Literal),
            "escape" => quoting = Some(Quoting::Escape),
            "no-group" => group = false,
            // `-f`: -a -U, and not -l / -s / --color (decode_switches)
            "f" => {
                hidden = Hidden::All;
                sort = Some(SortBy::None);
                if format == Some(Format::Long) {
                    format = None;
                }
                size = false;
                color = false;
            }
            "quote-name" => quoting = Some(Quoting::C),
            "quoting-style" => quoting = Some(xargmatch("--quoting-style", v, QUOTING_ARGS)?),
            "hide-control-chars" => hide_control = Some(true),
            "show-control-chars" => hide_control = Some(false),
            "width" => match line_length(v) {
                Some(n) => width = Some(n),
                None => {
                    return Err(UsageError::fatal(
                        format!("invalid line width: {}", quote_arg(v)),
                        2,
                    ));
                }
            },
            // xnumtoumax with base 0: decimal, 0x hex, 0 octal
            "tabsize" => match line_length(v) {
                Some(n) => tabsize = Some(n),
                None => {
                    return Err(UsageError::fatal(
                        format!("invalid tab size: {}", quote_arg(v)),
                        2,
                    ));
                }
            },
            "time-style" => time_style_opt = Some(v.to_string()),
            _ => {}
        }
    }
    let format = format.unwrap_or(if env.tty {
        Format::Columns
    } else {
        Format::OnePerLine
    });
    let mut warnings = Vec::new();
    // COLUMNS and TABSIZE are read only when the format needs them (decode_switches);
    // colours need the width too, to clear a wrapped line to its end
    let tabs_needed = format == Format::Columns;
    let columns_needed = tabs_needed || color;
    let width = match width {
        Some(w) => w,
        // measured, GNU 9.4: a 200-column terminal with COLUMNS=100 lists 200 wide; a
        // terminal of 0 columns falls back to COLUMNS, then 80
        None if columns_needed && env.term_cols.is_some() => env.term_cols.map_or(80, usize::from),
        None => match env
            .columns
            .as_deref()
            .filter(|c| !c.is_empty() && columns_needed)
        {
            Some(c) => line_length(c).unwrap_or_else(|| {
                warnings.push(format!(
                    "ignoring invalid width in environment variable COLUMNS: {}",
                    quote_arg(c)
                ));
                80
            }),
            None => 80,
        },
    };
    let tabsize = match tabsize {
        Some(t) => t,
        None => match env.tabsize.as_deref().filter(|_| tabs_needed) {
            Some(t) => line_length(t).unwrap_or_else(|| {
                warnings.push(format!(
                    "ignoring invalid tab size in environment variable TABSIZE: {}",
                    quote_arg(t)
                ));
                8
            }),
            None => 8,
        },
    };
    let hide_control = hide_control.unwrap_or(env.tty);
    let quoting = quoting
        .or_else(|| {
            env.quoting_style
                .as_deref()
                .and_then(|q| QUOTING_ARGS.iter().find(|(n, _)| *n == q).map(|(_, v)| *v))
        })
        .unwrap_or(if env.tty {
            Quoting::ShellEscape
        } else {
            Quoting::Literal
        });
    let sort = sort.unwrap_or(if format != Format::Long && time != TimeField::Mtime {
        SortBy::Time
    } else {
        SortBy::Name
    });
    let deref = deref.unwrap_or(
        if directory || indicator == Indicator::Classify || format == Format::Long {
            Deref::Never
        } else {
            Deref::CommandLineSymlinkToDir
        },
    );
    let time_style = if format != Format::Long {
        locale_style()
    } else {
        // `ls.c:2393-2452`: the style is read and validated *after* the option loop
        // (`error (LS_FAILURE, …)` for a `+FORMAT` at ls.c:2418, `argmatch_invalid ("time
        // style", …)` at ls.c:2435 → `usage (LS_FAILURE)` at ls.c:2448), so a getopt error
        // at a later argument wins: on a cut nothing is reported here and the fallback is
        // never used (the core drops this value). Without a cut the check is GNU's.
        match time_style(time_style_opt.or_else(|| env.time_style.clone())) {
            Ok(ts) => ts,
            Err(_) if cut => locale_style(),
            Err(e) => return Err(e),
        }
    };
    // `parse_ls_color`, after every switch: an unknown terminal or a bad LS_COLORS turns
    // the colours off
    let mut colors = None;
    if color {
        let b = |v: &Option<OsString>| v.as_ref().map(|v| v.as_encoded_bytes().to_vec());
        let p = colors::parse(
            b(&env.ls_colors).as_deref(),
            b(&env.term).as_deref(),
            b(&env.colorterm).as_deref(),
        );
        warnings.extend(p.warnings);
        colors = p.colors;
    }
    let icons = icons.then(|| {
        let v = env.icons.as_deref().unwrap_or("");
        crate::icons::Set::parse(v).unwrap_or_else(|| {
            warnings.push(format!(
                "GVNIX_ICONS is '{v}', not 'nerd' or 'emoji': using 'nerd'"
            ));
            Default::default()
        })
    });
    Ok(LsArgs {
        operands: m
            .get_many::<OsString>("operands")
            .map(|v| v.cloned().collect())
            .unwrap_or_default(),
        hidden,
        directory,
        format,
        owner,
        group,
        numeric,
        human,
        size,
        inode,
        sort,
        reverse,
        recursive,
        indicator,
        deref,
        time,
        color: colors.is_some(),
        colors: Arc::new(colors.unwrap_or_default()),
        icons,
        time_style,
        dirs_first,
        quoting,
        // run-phase state, never decided by the arguments: `run()` fills it
        gobbled: Gobbled::default(),
        codeset: env
            .codeset
            .unwrap_or(gvnix_applet_api::locale::Codeset::Utf8),
        hide_control,
        width,
        tabsize,
        tty: env.tty,
        // the run's zone (api-0.92): `TZ` as glibc 2.39 reads it — a zone file under
        // `TZDIR`, a POSIX string, or `/etc/localtime` when `TZ` is unset. `Tz::parse`
        // (the pilot's fixed-offset subset) read a zone name as UTC.
        tz: ctx.tz(),
        warnings,
    })
}

/// Whether `--icons=auto` may write them: not in a character set without them, nor on a
/// terminal that has only its own few characters.
fn icons_drawn(env: &Env) -> bool {
    env.codeset != Some(gvnix_applet_api::locale::Codeset::SingleByte)
        && !env
            .term
            .as_ref()
            .is_some_and(|t| t == "dumb" || t == "linux")
}

/// The `locale` style in the C locale: `%b %e  %Y` (old), `%b %e %H:%M` (recent).
fn locale_style() -> TimeStyle {
    TimeStyle::Format("%b %e  %Y".into(), "%b %e %H:%M".into())
}

/// `--time-style`/`TIME_STYLE` (ls.c 9.4 `decode_switches`). gvnix's locale is pinned to
/// C.UTF-8, which is a "hard" locale for gnulib, so `posix-` prefixes are stripped.
fn time_style(opt: Option<String>) -> Result<TimeStyle, UsageError> {
    let mut style = opt.unwrap_or_else(|| "locale".into());
    while let Some(rest) = style.strip_prefix("posix-") {
        style = rest.to_string();
    }
    if let Some(f) = style.strip_prefix('+') {
        return match f.split_once('\n') {
            None => Ok(TimeStyle::Format(f.to_string(), f.to_string())),
            Some((old, recent)) => {
                if recent.contains('\n') {
                    return Err(UsageError::fatal(
                        format!("invalid time style format {}", quote_arg(f)),
                        2,
                    ));
                }
                Ok(TimeStyle::Format(old.to_string(), recent.to_string()))
            }
        };
    }
    match argmatch(&style, TIME_STYLE_ARGS) {
        Ok(0) => Ok(TimeStyle::Format(
            "%Y-%m-%d %H:%M:%S.%N %z".into(),
            "%Y-%m-%d %H:%M:%S.%N %z".into(),
        )),
        Ok(1) => Ok(TimeStyle::Format(
            "%Y-%m-%d %H:%M".into(),
            "%Y-%m-%d %H:%M".into(),
        )),
        Ok(2) => Ok(TimeStyle::Format("%Y-%m-%d ".into(), "%m-%d %H:%M".into())),
        Ok(_) => Ok(locale_style()),
        Err(amb) => {
            let mut m = format!(
                "{} argument {} for {}\nValid arguments are:",
                if amb { "ambiguous" } else { "invalid" },
                quote_arg(&style),
                quote_arg("time style")
            );
            for (n, _) in TIME_STYLE_ARGS {
                m.push_str(&format!("\n  - [posix-]{n}"));
            }
            m.push_str("\n  - +FORMAT (e.g., +%H:%M) for a 'date'-style format");
            Err(UsageError::new(m).with_code(2))
        }
    }
}

trait FlagOrCount {
    fn get_flag_or_count(&self, id: &str) -> bool;
}

impl FlagOrCount for clap::ArgMatches {
    /// Whether the option was given at all (a flag set, or a value given).
    fn get_flag_or_count(&self, id: &str) -> bool {
        self.value_source(id) == Some(clap::parser::ValueSource::CommandLine)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::getopt::OptTable;

    pub fn args_env(argv: &[&str], env: &Env) -> Result<LsArgs, UsageError> {
        parse_via_clap(argv, env, false)
    }

    /// `parse_env` as the core calls it when its getopt check fails at the argument after
    /// these (api-0.80): `options_cut = true`, the value it returns is dropped.
    fn cut_env(argv: &[&str], env: &Env) -> Result<LsArgs, UsageError> {
        parse_via_clap(argv, env, true)
    }

    pub fn parse_via_clap(argv: &[&str], env: &Env, cut: bool) -> Result<LsArgs, UsageError> {
        let mut v = vec!["ls"];
        v.extend_from_slice(argv);
        let m = command().try_get_matches_from(v).expect("clap");
        let ctx = ParseCtx {
            prog: "ls".into(),
            options_cut: cut,
            ..Default::default()
        };
        parse_env(&m, env, &ctx)
    }

    fn a(argv: &[&str]) -> LsArgs {
        args_env(argv, &Env::default()).expect("parse")
    }

    fn e(argv: &[&str]) -> UsageError {
        args_env(argv, &Env::default()).unwrap_err()
    }

    #[test]
    fn non_tty_defaults() {
        let x = a(&[]);
        assert_eq!(x.format, Format::OnePerLine);
        assert_eq!(x.quoting, Quoting::Literal);
        assert!(!x.hide_control);
        assert_eq!(x.sort, SortBy::Name);
        assert_eq!(x.deref, Deref::CommandLineSymlinkToDir);
        assert_eq!(x.width, 80);
        assert_eq!(x.tabsize, 8);
    }

    #[test]
    fn tty_defaults() {
        let x = args_env(
            &[],
            &Env {
                tty: true,
                ..Env::default()
            },
        )
        .unwrap();
        assert_eq!(x.format, Format::Columns);
        assert_eq!(x.quoting, Quoting::ShellEscape);
        assert!(x.hide_control);
    }

    #[test]
    fn order_matters_as_in_decode_switches() {
        assert_eq!(
            a(&["-l", "-1"]).format,
            Format::Long,
            "-1 has no effect after -l"
        );
        assert_eq!(a(&["-1", "-l"]).format, Format::Long);
        assert_eq!(a(&["-C", "-1"]).format, Format::OnePerLine);
        assert_eq!(a(&["-l", "-C"]).format, Format::Columns);
        assert_eq!(a(&["-u", "-c"]).time, TimeField::Ctime);
        assert_eq!(a(&["-c", "--time=atime"]).time, TimeField::Atime);
        assert_eq!(a(&["-t", "-S"]).sort, SortBy::Size);
        assert_eq!(a(&["-S", "--sort=time"]).sort, SortBy::Time);
        assert_eq!(a(&["-N", "-Q"]).quoting, Quoting::C);
        assert_eq!(a(&["-Q", "--quoting-style=shell"]).quoting, Quoting::Shell);
        assert_eq!(a(&["-h", "--si"]).human, Some(true));
    }

    #[test]
    fn long_variants() {
        let x = a(&["-g"]);
        assert!(x.long() && !x.owner && x.group);
        let x = a(&["-o"]);
        assert!(x.long() && x.owner && !x.group);
        let x = a(&["-n"]);
        assert!(x.long() && x.numeric);
        assert_eq!(
            a(&["--full-time"]).time_style,
            time_style(Some("full-iso".into())).unwrap()
        );
    }

    #[test]
    fn u_and_c_sort_by_time_without_l() {
        assert_eq!(a(&["-u"]).sort, SortBy::Time);
        assert_eq!(a(&["-c"]).sort, SortBy::Time);
        assert_eq!(a(&["-lu"]).sort, SortBy::Name);
        assert_eq!(a(&["-lut"]).sort, SortBy::Time);
        assert_eq!(a(&["--time=birth"]).sort, SortBy::Time);
    }

    #[test]
    fn deref_defaults() {
        assert_eq!(a(&["-l"]).deref, Deref::Never);
        assert_eq!(a(&["-d"]).deref, Deref::Never);
        assert_eq!(a(&["-F"]).deref, Deref::Never);
        assert_eq!(a(&["-p"]).deref, Deref::CommandLineSymlinkToDir);
        assert_eq!(a(&["-L"]).deref, Deref::Always);
        assert_eq!(a(&["-lH"]).deref, Deref::CommandLine);
    }

    #[test]
    fn hidden_and_indicators() {
        assert_eq!(a(&["-a"]).hidden, Hidden::All);
        assert_eq!(a(&["-aA"]).hidden, Hidden::AlmostAll);
        assert_eq!(a(&["-F"]).indicator, Indicator::Classify);
        assert_eq!(a(&["--classify=never"]).indicator, Indicator::None);
        assert_eq!(
            a(&["--classify=auto"]).indicator,
            Indicator::None,
            "not a tty"
        );
        assert_eq!(a(&["-p"]).indicator, Indicator::Slash);
        assert_eq!(a(&["--file-type"]).indicator, Indicator::FileType);
        assert_eq!(a(&["-F", "-p"]).indicator, Indicator::Slash);
    }

    #[test]
    fn argmatch_takes_unambiguous_prefixes() {
        assert_eq!(a(&["--time=acc"]).time, TimeField::Atime);
        assert_eq!(a(&["--time=st"]).time, TimeField::Ctime);
        assert_eq!(a(&["--sort=ext"]).sort, SortBy::Extension);
        assert_eq!(
            a(&["--quoting-style=shell-a"]).quoting,
            Quoting::ShellAlways
        );
        let m = e(&["--quoting-style=shell-e"]).message;
        assert!(
            m.starts_with("ambiguous argument ‘shell-e’ for ‘--quoting-style’"),
            "{m}"
        );
    }

    #[test]
    fn argmatch_messages_as_gnu() {
        let x = e(&["--time=bad"]);
        assert_eq!(x.code, Some(1));
        assert!(x.hint);
        assert_eq!(
            x.message,
            "invalid argument ‘bad’ for ‘--time’\nValid arguments are:\n  - ‘atime’, ‘access’, ‘use’\n  - ‘ctime’, ‘status’\n  - ‘mtime’, ‘modification’\n  - ‘birth’, ‘creation’"
        );
        let x = e(&["--classify=bad"]);
        assert!(x.message.ends_with(
            "  - ‘always’, ‘yes’, ‘force’\n  - ‘never’, ‘no’, ‘none’\n  - ‘auto’, ‘tty’, ‘if-tty’"
        ));
    }

    #[test]
    fn shortcuts() {
        assert_eq!(a(&["-b"]).quoting, Quoting::Escape);
        assert!(!a(&["-lG"]).group);
        let f = a(&["-lsf"]);
        assert_eq!(
            (f.hidden, f.sort, f.format, f.size),
            (Hidden::All, SortBy::None, Format::OnePerLine, false)
        );
        assert_eq!(a(&["-f", "-l"]).format, Format::Long);
    }

    #[test]
    fn width_and_tabsize() {
        assert_eq!(a(&["-w", "40"]).width, 40);
        assert_eq!(a(&["-w", "0"]).width, 0);
        assert_eq!(a(&["-w", "0x10"]).width, 16);
        assert_eq!(
            a(&["-w", "99999999999999999999999"]).width,
            0,
            "too large is no limit"
        );
        let x = e(&["-w", "x"]);
        assert_eq!(
            (x.message.as_str(), x.code, x.hint),
            ("invalid line width: ‘x’", Some(2), false)
        );
        assert!(e(&["-w", "-1"]).message.contains("‘-1’"));
        assert_eq!(a(&["-T", "4"]).tabsize, 4);
        assert_eq!(e(&["-T", "x"]).message, "invalid tab size: ‘x’");
        let x = args_env(
            &["-C"],
            &Env {
                columns: Some("100".into()),
                ..Env::default()
            },
        )
        .unwrap();
        assert_eq!(x.width, 100, "COLUMNS is read for -C");
        let x = args_env(
            &[],
            &Env {
                columns: Some("100".into()),
                ..Env::default()
            },
        )
        .unwrap();
        assert_eq!(x.width, 80, "and only when a format needs it");
        let x = args_env(
            &["-w", "30"],
            &Env {
                columns: Some("100".into()),
                ..Env::default()
            },
        )
        .unwrap();
        assert_eq!(x.width, 30);
        // the terminal (api-0.129) before COLUMNS, as GNU 9.4 (measured on a 200x24 pty
        // with COLUMNS=100: 200 wide); 0 columns falls back to COLUMNS; -w before both
        let t = |cols: Option<u16>, w: &[&str]| {
            args_env(
                &[&["-C"], w].concat(),
                &Env {
                    tty: true,
                    term_cols: cols,
                    columns: Some("100".into()),
                    ..Env::default()
                },
            )
            .unwrap()
            .width
        };
        assert_eq!(t(Some(200), &[]), 200);
        assert_eq!(t(None, &[]), 100);
        assert_eq!(t(Some(200), &["-w", "30"]), 30);
    }

    #[test]
    fn time_styles() {
        let f = |s: &str| a(&["-l", &format!("--time-style={s}")]).time_style;
        assert_eq!(
            f("long-iso"),
            TimeStyle::Format("%Y-%m-%d %H:%M".into(), "%Y-%m-%d %H:%M".into())
        );
        assert_eq!(f("posix-iso"), f("iso"));
        assert_eq!(f("+%Y"), TimeStyle::Format("%Y".into(), "%Y".into()));
        assert_eq!(f("+%Y\n%H"), TimeStyle::Format("%Y".into(), "%H".into()));
        assert_eq!(f("loc"), locale_style());
        let x = e(&["-l", "--time-style=bad"]);
        assert!(x.message.starts_with(
            "invalid argument ‘bad’ for ‘time style’\nValid arguments are:\n  - [posix-]full-iso"
        ));
        assert!(
            e(&["-l", "--time-style=+a\nb\nc"])
                .message
                .starts_with("invalid time style format")
        );
        // without -l the style is not looked at (GNU)
        assert!(args_env(&["--time-style=bad"], &Env::default()).is_ok());
        let x = args_env(
            &["-l"],
            &Env {
                time_style: Some("long-iso".into()),
                ..Env::default()
            },
        )
        .unwrap();
        assert_eq!(x.time_style, f("long-iso"));
    }

    #[test]
    fn environment_quoting_style() {
        let x = args_env(
            &[],
            &Env {
                quoting_style: Some("c".into()),
                ..Env::default()
            },
        )
        .unwrap();
        assert_eq!(x.quoting, Quoting::C);
        let x = args_env(
            &["-N"],
            &Env {
                quoting_style: Some("c".into()),
                ..Env::default()
            },
        )
        .unwrap();
        assert_eq!(x.quoting, Quoting::Literal);
        let x = args_env(
            &[],
            &Env {
                quoting_style: Some("bogus".into()),
                ..Env::default()
            },
        )
        .unwrap();
        assert_eq!(x.quoting, Quoting::Literal);
    }

    #[test]
    fn out_of_scope_options_are_refused() {
        for (args, flag) in [
            (&["-x"][..], "-x"),
            (&["--zero"], "--zero"),
            (&["-m"], "-m"),
            (&["--format=long"], "--format"),
            (&["--hyperlink"], "--hyperlink"),
            (&["-Z"], "-Z"),
            (&["-k"], "-k"),
            (&["--block-size=K"], "--block-size"),
            (&["-D"], "-D"),
            (&["--indicator-style=slash"], "--indicator-style"),
            (&["--hide=x"], "--hide"),
            (&["-I", "x"], "-I"),
            (&["-B"], "-B"),
            (&["--sort=width"], "--sort=width"),
        ] {
            assert_eq!(
                e(args).message,
                format!("option '{flag}' is not supported by gvnix yet"),
                "{args:?}"
            );
        }
    }

    #[test]
    fn colour_when_asked_and_when_the_terminal_has_it() {
        let env = |tty, term: &str, ls_colors: &str| Env {
            tty,
            term: Some(term.into()),
            ls_colors: Some(ls_colors.into()),
            ..Env::default()
        };
        let on = |argv: &[&str], e: &Env| args_env(argv, e).unwrap().color;
        let x = env(false, "xterm", "");
        assert!(on(&["--color"], &x) && on(&["--color=always"], &x));
        assert!(!on(&[], &x) && !on(&["--color=never"], &x));
        assert!(!on(&["--color=auto"], &x), "auto off a tty is never");
        assert!(on(&["--color=auto"], &env(true, "xterm", "")));
        assert!(!on(&["--color"], &env(true, "dumb", "")));
        assert!(on(&["--color"], &env(true, "dumb", "di=1")));
        // ls.c 9.4: `-f` turns it off, a later `--color` on again
        assert!(!on(&["--color", "-f"], &x) && on(&["-f", "--color"], &x));
        let bad = args_env(&["--color"], &env(false, "xterm", "zz=1")).unwrap();
        assert!(!bad.color);
        assert_eq!(bad.warnings.len(), 2, "{:?}", bad.warnings);
        let quiet = args_env(&[], &env(false, "xterm", "zz=1")).unwrap();
        assert!(
            quiet.warnings.is_empty(),
            "read only when colours are asked for"
        );
    }

    // --- api-0.80: option values are checked in GNU's order (`OPTIONS_IN_ORDER`, 04 §2) ---

    /// What the core does for an applet with `OPTIONS_IN_ORDER` (api-0.80, 04 §2 "Value
    /// errors before a later getopt error", `crates/gvnix-applet-api/src/registry.rs:217-234`):
    /// the getopt table is checked first (`OptTable::check_at`); when it fails at argument
    /// *k*, `parse()` is called on the arguments before *k* with `options_cut = true`, and
    /// an `Err` from there is what the user sees while an `Ok` makes the core print its
    /// own message. Without a getopt error `parse()` sees every argument, `options_cut`
    /// false.
    fn core_parse(argv: &[&str]) -> Result<LsArgs, UsageError> {
        let cmd = command();
        let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
        let (args, cut): (Vec<OsString>, bool) = match OptTable::new(&cmd).check_at(&raw) {
            Ok(keep) => (raw[..keep.min(raw.len())].to_vec(), false),
            Err((at, _)) => (raw[..at].to_vec(), true),
        };
        let m = cmd
            .try_get_matches_from(std::iter::once(OsString::from("ls")).chain(args.iter().cloned()))
            .expect("clap takes the arguments before the one getopt failed on");
        let ctx = ParseCtx {
            prog: "ls".into(),
            args,
            options_cut: cut,
            ..Default::default()
        };
        parse(&m, &ctx)
    }

    /// `head`, then `mid` (an operand, or nothing), then `tail`: the three placements of
    /// the option pair around an operand.
    fn argv_of<'a>(head: Vec<&'a str>, mid: Vec<&'a str>, tail: Vec<&'a str>) -> Vec<&'a str> {
        head.iter()
            .chain(mid.iter())
            .chain(tail.iter())
            .copied()
            .collect()
    }

    #[test]
    fn an_in_loop_value_error_wins_over_a_later_getopt_error() {
        // `decode_switches` refuses these values while its loop reads the option: `-w` at
        // ls.c:2023-2027 (`invalid line width`), `-T` at ls.c:2102-2104 (`invalid tab size`,
        // `xnumtoumax`), and the `XARGMATCH` calls at ls.c:2055 (`--classify`), ls.c:2135
        // (`--sort`), ls.c:2143 (`--time`), ls.c:2160 (`--color`), ls.c:2193
        // (`--quoting-style`). glibc never reaches the tail, so the value is the error:
        // `ls -w x -T` says `invalid line width: ‘x’`, not that `-T` has no value. The
        // text itself is pinned by `width_and_tabsize`, `argmatch_messages_as_gnu` and
        // the `ls-order-*` goldens; here a cut must give the very error the no-cut parse
        // gives, with GNU's status and `Try` line.
        let heads = [
            (vec!["-w", "x"], 2, false),
            (vec!["-T", "x"], 2, false),
            (vec!["--classify=x"], 1, true),
            (vec!["--color=x"], 1, true),
            (vec!["--sort", "x"], 1, true),
            (vec!["--time=x"], 1, true),
            (vec!["--quoting-style", "x"], 1, true),
        ];
        // The tails: a value-taking short option with no value (ls.c:1919's optstring
        // `"…uvw:x…I:LNQRST:UXZ1"` gives `-w`, `-T`, `-I`), an unknown short option, an
        // unknown long one. An operand in between is permuted by glibc and changes nothing.
        let tails = [vec!["-I"], vec!["-y"], vec!["--bogus"]];
        for (head, code, hint) in heads {
            let plain = e(&head[..]);
            assert_eq!((plain.code, plain.hint), (Some(code), hint), "{head:?}");
            for tail in &tails {
                for mid in &[Vec::<&str>::new(), vec!["f.txt"]] {
                    let argv = argv_of(head.clone(), mid.clone(), tail.clone());
                    let cut = core_parse(&argv[..]).unwrap_err();
                    assert_eq!(cut.message, plain.message, "{argv:?}");
                    assert_eq!(cut.code, Some(code), "{argv:?}");
                    assert_eq!(cut.hint, hint, "{argv:?}");
                }
            }
        }
    }

    #[test]
    fn a_cut_reports_nothing_for_the_time_style_gnu_validates_after_its_loop() {
        // In the loop, `case TIME_STYLE_OPTION:` is only `time_style_option = optarg;`
        // (ls.c:2198-2199); the value is decoded *after* the loop, inside
        // `if (format == long_format)` (ls.c:2393): the `+FORMAT` form at ls.c:2418
        // (`error (LS_FAILURE, …invalid time style format…)`), the table at ls.c:2435
        // (`argmatch_invalid ("time style", …)`) and ls.c:2448 (`usage (LS_FAILURE)`).
        // So glibc's error at a later argument wins: the cut answers `Ok` and the core
        // prints its own message; the fallback style is never used, since the core
        // drops this value.
        let cases = [
            (
                vec!["-l", "--time-style=x", "-I"],
                "option requires an argument -- 'I'",
            ),
            (
                vec!["-l", "--time-style=x", "--bogus"],
                "unrecognized option '--bogus'",
            ),
            (
                vec!["-l", "--time-style=+a\nb\nc", "-y"],
                "invalid option -- 'y'",
            ),
            (
                vec!["-l", "--time-style=x", "-w", "5", "-I"],
                "option requires an argument -- 'I'",
            ),
        ];
        for (argv, msg) in cases {
            let ok = core_parse(&argv[..]);
            assert!(ok.is_ok(), "{argv:?}: a cut reports no post-loop error");
            let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
            let (_, got) = OptTable::new(&command()).check_at(&raw[..]).unwrap_err();
            assert_eq!(
                got, msg,
                "{argv:?}: the core's getopt message is what the user sees"
            );
        }
        // Without a cut the same value reaches the post-loop check, as GNU does when its
        // loop finishes (`ls-err-time-style`, `ls-err-time-style-format-lines`).
        let x = e(&["-l", "--time-style=x"]);
        assert_eq!((x.code, x.hint), (Some(2), true), "usage (LS_FAILURE)");
        assert!(
            x.message
                .starts_with("invalid argument ‘x’ for ‘time style’"),
            "{}",
            x.message
        );
        let y = e(&["-l", "--time-style=+a\nb\nc"]);
        assert_eq!((y.code, y.hint), (Some(2), false));
        assert!(y.message.starts_with("invalid time style format"));
        // `options_cut` is what splits the two, with nothing else in the arguments:
        assert!(cut_env(&["-l", "--time-style=x"], &Env::default()).is_ok());
        assert!(args_env(&["-l", "--time-style=x"], &Env::default()).is_err());
    }

    #[test]
    fn a_cut_does_not_preempt_the_getopt_error_with_an_unsupported_option() {
        // The pilot refuses an out-of-scope option (spec card §3) with its own message,
        // which `ls.c` never prints: its loop *accepts* those options, so with a getopt
        // error after them the reference reports that error (`ls -x -I`, measured). Not
        // without a cut, where the refusal stands (`out_of_scope_options_are_refused`).
        for argv in &[
            vec!["-x", "-I"],
            vec!["--format=long", "--bogus"],
            vec!["--hyperlink=always", "-y"],
            vec!["-B", "-w", "5", "-T"],
        ] {
            let ok = core_parse(&argv[..]);
            assert!(
                ok.is_ok(),
                "{argv:?}: no error of GNU's loop in these arguments"
            );
        }
        assert_eq!(
            e(&["-x"]).message,
            "option '-x' is not supported by gvnix yet",
            "without a cut the refusal stands"
        );
        assert_eq!(
            e(&["--hyperlink=always"]).message,
            "option '--hyperlink' is not supported by gvnix yet"
        );
    }

    #[test]
    fn the_getopt_error_wins_when_the_bad_option_comes_first() {
        // The cut is empty or carries nothing wrong, so `parse()` reports nothing and the
        // core's own message is printed (`ls-order-*-getopt-wins`, `ls-err-usage*`).
        // A value-taking option with no value must be last to fail at all (`ls -I -T x`
        // is glibc's `-I` taking `-T` as its value), so the leading failures here are an
        // unknown short option, one inside a cluster, and an unknown long one.
        for (argv, msg) in [
            (vec!["-y", "-w", "x"], "invalid option -- 'y'"),
            (vec!["-Qy", "-T", "x"], "invalid option -- 'y'"),
            (vec!["--bogus", "--time=x"], "unrecognized option '--bogus'"),
        ] {
            let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
            let (_, got) = OptTable::new(&command())
                .check_at(raw.as_ref())
                .unwrap_err();
            assert_eq!(got, msg, "{argv:?}");
            assert!(core_parse(&argv[..]).is_ok(), "{argv:?}");
        }
    }

    /// The counted operands are run-phase state: the copy of the arguments the text formatter
    /// holds must share the cell, or the widening never reaches it. `wc` keeps the same test
    /// for its own column widths (`applets/wc/src/args.rs:833`).
    #[test]
    fn the_counted_operands_reach_the_formatters_copy() {
        use gvnix_applet_api::prelude::*;
        let parsed = a(&["-l", "d/f", "d"]);
        let text = parsed.clone();
        let m = FileMeta {
            kind: FileKind::Dir,
            size: 4096,
            ..Default::default()
        };
        text.gobbled.add(Deferred {
            meta: m,
            owner: None,
            group: None,
        });
        let got = parsed.gobbled.deferred();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].meta.size, 4096);
        assert!(a(&["-l", "d/f"]).gobbled.deferred().is_empty());
    }
}
