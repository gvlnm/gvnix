//! Arguments. `command()` starts from upstream `uu_app()`
//! (`vendor/uutils-coreutils/src/uu/du/src/du.rs:1317-1600`), with two changes recorded in
//! `UPSTREAM.md` (no `-A` for `--apparent-size` and no `-v/--verbose`: GNU has neither)
//! and the options in GNU's `long_options` order (`du.c:215-241`), because the core's
//! option check prints glibc's ambiguity list in that order (04 §2).
//!
//! `parse()` replays the options in command-line order, as GNU's `getopt_long` loop does
//! (`du.c:755-910`), because their effects overwrite each other: the last of `-h`/`--si`/
//! `-k`/`-m`/`-b`/`-B` decides how sizes print, and the last of `-L`/`-P`/`-H`/`-D`
//! decides which links are followed.
//!
//! What GNU prints while it reads the options, and what it does just after, is kept as an
//! ordered list of [`Step`]s for `run()` to execute. It has to be run-time: the `-X` files
//! and the `--files0-from` list are opened there (`parse()` has no file system), and GNU
//! interleaves those diagnostics with the `-d`/`-t` ones and with its `Try` line — the
//! exact text and exit status of every combination is in `tests/golden/text.yaml` and
//! `tests/golden/errors.yaml`.

use crate::numbers::{NumErr, xstrtol};
use gvnix_applet_api::prelude::*;

pub use crate::upstream::options::*;

/// GNU's `-P` (default), `-H`/`-D`, `-L`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Deref {
    #[default]
    Never,
    /// `-H`/`-D`: only the operands.
    Args,
    /// `-L`.
    All,
}

/// Which time `--time` reports. The card's field is `mtime` (04 §3.1) whatever the word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeField {
    Mtime,
    Atime,
    Ctime,
}

/// gnulib's `human_readable` option bits that survive in `du`: `human_autoscale`,
/// `human_SI`, `human_base_1024`, `human_B`, `human_group_digits` (human.h:38-70).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Human {
    pub autoscale: bool,
    pub si: bool,
    pub base1024: bool,
    /// Print a trailing `B` (`-B KB`, the `human_B` bit from human.c:450-453).
    pub b_suffix: bool,
    /// Thousands separators (`-B "'1000`); the C locale has none, so nothing is grouped.
    pub group: bool,
}

/// How a size prints: `output_block_size` and `human_output_opts` of `du.c`.
#[derive(Clone, Copy, Debug, Default)]
pub struct BlockFormat {
    pub block_size: u64,
    pub human: Human,
}

/// One thing GNU does between the first option and the first traversal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// `error (0, …)`: print, and remember that the run failed (`ok = false`).
    Say(String),
    /// Print and exit 1 at once, with no `Try` line: `xstrtol_fatal` (xstrtol-error.c:75).
    Die(String),
    /// Print the message and the `Try` line, and exit 1: `usage (EXIT_FAILURE)` after an
    /// explicit error, and `xargmatch`'s own ending.
    DieTry(String),
    /// Print and continue: GNU's `error (0, 0, _("warning: …"))`.
    Warn(String),
    /// The end of the option loop: if anything `Say`ed (or a `-X` file failed), the `Try`
    /// line and exit 1 follow here (`du.c:911-912`).
    EndLoop,
    /// `add_exclude (exclude, PATTERN, EXCLUDE_WILDCARDS)`.
    AddPattern(Vec<u8>),
    /// `add_exclude_file (…)`: read the patterns of one `-X` FILE.
    ReadExclude(OsString),
    /// `freopen (F, "r", stdin)`: the `--files0-from` list. On failure GNU exits with
    /// `cannot open F for reading` and no `Try` line (`du.c:1013-1014`).
    OpenFiles0(OsString),
}

#[derive(Clone, Debug)]
pub struct DuArgs {
    /// As given; empty means `.` (`du.c:1032`).
    pub operands: Vec<OsString>,
    pub all: bool,
    pub summarize: bool,
    pub total: bool,
    pub separate_dirs: bool,
    pub count_links: bool,
    pub one_file_system: bool,
    pub deref: Deref,
    pub inodes: bool,
    pub null: bool,
    pub apparent_size: bool,
    /// `max_depth`: `None` is GNU's `IDX_MAX`.
    pub max_depth: Option<usize>,
    /// `--threshold`, in bytes: `None` is no filter. Negative prints entries at or below.
    pub threshold: Option<i64>,
    pub time: Option<TimeField>,
    /// The `strftime` format `--time` prints (`du.c:965-992`).
    pub time_format: String,
    /// `--files0-from=F`; `Some("-")` reads the stage input (`du.c:881`, `996-1017`).
    pub files0_from: Option<OsString>,
    /// `TZ`, `TZDIR` and `/etc/localtime` as glibc reads them, for the time formats
    /// (`du.c:899`, `localtz`). The core's `ParseCtx::tz` (api-0.92): zone files, POSIX
    /// DST rules, UTC when nothing names a zone.
    pub tz: Tz,
    pub fmt: BlockFormat,
    /// GNU's option-phase actions, in order; the walk starts after the last one.
    pub steps: Vec<Step>,
}

/// `time_args`/`time_types` (`du.c:348-352`).
const TIME_ARGS: &[(&str, TimeField)] = &[
    ("atime", TimeField::Atime),
    ("access", TimeField::Atime),
    ("use", TimeField::Atime),
    ("ctime", TimeField::Ctime),
    ("status", TimeField::Ctime),
];

/// `time_style_args`/`time_style_types` (`du.c:365-371`).
const TIME_STYLE_ARGS: &[(&str, &str)] = &[
    ("full-iso", "%Y-%m-%d %H:%M:%S.%N %z"),
    ("long-iso", "%Y-%m-%d %H:%M"),
    ("iso", "%Y-%m-%d"),
];

/// `-t`'s suffix list, `xstrtoimax (…, "kKmMGTPEZYRQ0")` (`du.c:841-842`). Note it is not
/// `-B`'s list (`human.c:439-440`, `SIZE_SUFFIXES_DU`): `-t 1g` and `-t 1e` are refused
/// while `-B 1g` is read.
const THRESHOLD_SUFFIXES: &str = "kKmMGTPEZYRQ0";
/// `-B`'s suffix list, as `gnu::SIZE_SUFFIXES_DU`.
const BLOCK_SUFFIXES: &str = gvnix_applet_api::gnu::SIZE_SUFFIXES_DU;

fn flag(
    id: &'static str,
    short: Option<char>,
    long: impl Into<Option<&'static str>>,
    help: &'static str,
) -> Arg {
    let mut a = Arg::new(id).help(help).action(ArgAction::SetTrue);
    if let Some(s) = short {
        a = a.short(s);
    }
    if let Some(l) = long.into() {
        a = a.long(l);
    }
    a
}

/// A `required_argument` option: the next word whatever it starts with, or `=`-attached.
fn valued(id: &'static str, short: Option<char>, long: &'static str, help: &'static str) -> Arg {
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

/// An `optional_argument` option: only `=` attaches a value (`du.c:337` `{"time",
/// optional_argument, …}`), so `--time atime` leaves `atime` as an operand.
///
/// `NO_VALUE` stands for GNU's `optarg == NULL`: a bare `--time` and `--time=` are
/// different to `argmatch` (the first means `mtime`, the second is an ambiguous empty
/// argument), and an argument can never contain a NUL byte, so the sentinel cannot be
/// confused with a value.
fn optional(id: &'static str, long: &'static str, help: &'static str) -> Arg {
    Arg::new(id)
        .long(long)
        .help(help)
        .action(ArgAction::Append)
        .num_args(0..=1)
        .require_equals(true)
        .default_missing_value(NO_VALUE)
        .value_parser(value_parser!(OsString))
}

/// The value of an `optional_argument` option that was not given.
pub const NO_VALUE: &str = "\0";

/// The options in GNU's `long_options` order, then the short-only ones (`-k`, `-m`, `-H`).
pub fn command() -> clap::Command {
    clap::Command::new("du")
        .version(<crate::Du as AppletImpl>::META.version)
        .about("Summarize device usage of the set of FILEs, recursively for directories.")
        .override_usage("du [OPTION]... [FILE]...\n  or:  du [OPTION]... --files0-from=F")
        .infer_long_args(true)
        .args_override_self(true)
        // `-h` is --human-readable and there is no `-V`: clap's automatic flags are off
        // and `--help`/`--version` are declared as the core's glibc-style options expect.
        .disable_help_flag(true)
        .disable_version_flag(true)
        .arg(flag(ALL, Some('a'), Some(ALL), "write counts for all files, not just directories"))
        .arg(flag(APPARENT_SIZE, None, Some(APPARENT_SIZE), "print apparent sizes rather than device usage; although the apparent size is usually smaller, it may be larger due to holes in ('sparse') files, internal fragmentation, indirect blocks, and the like"))
        .arg(valued(BLOCK_SIZE, Some('B'), BLOCK_SIZE, "scale sizes by SIZE before printing them; e.g., '-BM' prints sizes in units of 1,048,576 bytes").value_name("SIZE"))
        .arg(flag(BYTES, Some('b'), "bytes", "equivalent to '--apparent-size --block-size=1'"))
        .arg(flag(COUNT_LINKS, Some('l'), "count-links", "count sizes many times if hard linked"))
        .arg(flag(DEREFERENCE, Some('L'), DEREFERENCE, "dereference all symbolic links"))
        // GNU's help shows only `-D`, but `-H` is accepted too (`du.c:241` case 'H': the
        // same as `--dereference-args`, the form other tools use). The core reads the
        // short letters from clap's *visible* aliases (getopt.rs:103), so `-H` has to be
        // one; clap then prints it as `[alias: -H]` in the `-D` row.
        .arg(flag(DEREFERENCE_ARGS, Some('D'), DEREFERENCE_ARGS, "dereference only symlinks that are listed on the command line").visible_short_alias('H'))
        .arg(valued(EXCLUDE, None, EXCLUDE, "exclude files that match PATTERN").value_name("PATTERN"))
        .arg(valued(EXCLUDE_FROM, Some('X'), "exclude-from", "exclude files that match any pattern in FILE").value_name("FILE"))
        .arg(valued(FILES0_FROM, None, FILES0_FROM, "summarize device usage of the NUL-terminated file names specified in file F; if F is -, read names from standard input").value_name("F"))
        .arg(flag(HUMAN_READABLE, Some('h'), "human-readable", "print sizes in human readable format (e.g., 1K 234M 2G)"))
        .arg(flag(INODES, None, INODES, "list inode usage information instead of block usage"))
        .arg(flag(SI, None, SI, "like -h, but use powers of 1000 not 1024"))
        .arg(valued(MAX_DEPTH, Some('d'), "max-depth", "print the total for a directory (or file, with --all) only if it is N or fewer levels below the command line argument; --max-depth=0 is the same as --summarize").value_name("N"))
        .arg(flag(NULL, Some('0'), "null", "end each output line with NUL, not newline"))
        .arg(flag(NO_DEREFERENCE, Some('P'), NO_DEREFERENCE, "don't follow any symbolic links (this is the default)"))
        .arg(flag(ONE_FILE_SYSTEM, Some('x'), ONE_FILE_SYSTEM, "skip directories on different file systems"))
        .arg(flag(SEPARATE_DIRS, Some('S'), "separate-dirs", "for directories do not include size of subdirectories"))
        .arg(flag(SUMMARIZE, Some('s'), SUMMARIZE, "display only a total for each argument"))
        // `options::TOTAL` is uutils' argument id ("c"), not its long name: GNU's is
        // `--total` (du.c:226). Same for the other one-letter ids, which are written out
        // above (`--bytes`, `--null`, `--max-depth`).
        .arg(flag(TOTAL, Some('c'), "total", "produce a grand total"))
        .arg(valued(THRESHOLD, Some('t'), THRESHOLD, "exclude entries smaller than SIZE if positive, or entries greater than SIZE if negative").value_name("SIZE"))
        .arg(optional(TIME, TIME, "show time of the last modification of any file in the directory, or any of its subdirectories; with =WORD, show atime, access, use, ctime or status instead").value_name("WORD"))
        .arg(valued(TIME_STYLE, None, "time-style", "show times using STYLE, which can be: full-iso, long-iso, iso, or +FORMAT; FORMAT is interpreted like in 'date'").value_name("STYLE"))
        .arg(flag(BLOCK_SIZE_1K, Some('k'), None::<&'static str>, "like --block-size=1K"))
        .arg(flag(BLOCK_SIZE_1M, Some('m'), None::<&'static str>, "like --block-size=1M"))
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
            Arg::new(OPERANDS)
                .num_args(0..)
                .value_parser(value_parser!(OsString)),
        )
}

/// Options that take a value, in the ids `parse()` reads them by.
const VALUED: &[&str] = &[
    BLOCK_SIZE,
    EXCLUDE,
    EXCLUDE_FROM,
    FILES0_FROM,
    MAX_DEPTH,
    THRESHOLD,
    TIME,
    TIME_STYLE,
];

/// One option occurrence: its id, and its value as text when it takes one.
type Ev<'a> = (usize, &'a str, Option<OsString>);

/// The occurrences of every option, in command-line order (the pattern `ls` and `wc` use).
fn events<'a>(m: &'a ArgMatches, ids: &[&'static str]) -> Vec<Ev<'a>> {
    let mut ev: Vec<Ev> = Vec::new();
    for id in ids {
        if m.value_source(id) != Some(clap::parser::ValueSource::CommandLine) {
            continue;
        }
        let Some(idx) = m.indices_of(id) else {
            continue;
        };
        if VALUED.contains(id) {
            let vals: Vec<OsString> = m
                .get_many::<OsString>(id)
                .map(|v| v.cloned().collect())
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
    ev
}

/// Parse `argv` the way a unit test would: through `command()`, and panic if clap refuses.
#[cfg(test)]
pub(crate) fn matches_for(argv: &[&str]) -> ArgMatches {
    command()
        .try_get_matches_from(std::iter::once("du".into()).chain(argv.iter().map(OsString::from)))
        .unwrap_or_else(|e| panic!("clap must accept {argv:?}: {e}"))
}

#[cfg(test)]
pub(crate) fn ctx_for(argv: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "du".into(),
        args: argv.iter().map(OsString::from).collect(),
        ..Default::default()
    }
}

fn os(v: &OsString) -> String {
    v.to_string_lossy().into_owned() // lint: allow(lossy) a value named in a message
}

fn q(s: &str) -> String {
    quote_arg(s)
}

/// `gnulib argmatch` (argmatch.c:75-108): an exact match, else an unambiguous prefix;
/// prefixes naming the same value are not ambiguous. `Err(true)` is the ambiguous case.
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

/// `argmatch_invalid` + `argmatch_valid` (argmatch.c:126-156, 160-180): the message and
/// the list of accepted values, grouped by the value they name.
fn argmatch_msg<T: Copy + PartialEq>(
    context: &str,
    arg: &str,
    ambiguous: bool,
    table: &[(&str, T)],
) -> String {
    let mut m = format!(
        "{} argument {} for {}\nValid arguments are:",
        if ambiguous { "ambiguous" } else { "invalid" },
        q(arg),
        q(context)
    );
    let mut i = 0;
    while i < table.len() {
        let v = table[i].1;
        let mut names = vec![q(table[i].0)];
        let mut j = i + 1;
        while j < table.len() && table[j].1 == v {
            names.push(q(table[j].0));
            j += 1;
        }
        m.push_str(&format!("\n  - {}", names.join(", ")));
        i = j;
    }
    m
}

/// `humblock`/`human_options` (human.c:413-473) for one `-B` or `BLOCK_SIZE` spec.
/// `Ok` carries the value it leaves in `*block_size` and the option bits; a `*block_size`
/// of 0 is `LONGINT_INVALID` (`human.c:467-471`), which the caller reports.
fn humblock(spec: &str) -> (u64, Human, Option<NumErr>) {
    let mut human = Human::default();
    let mut spec = spec;
    if let Some(rest) = spec.strip_prefix('\'') {
        human.group = true; // human.c:425-429
        spec = rest;
    }
    // `ARGMATCH (spec, block_size_args, …)` (human.c:431, block_size_args at 400): an
    // exact name or an unambiguous prefix, so `du -B s` is `--si` and `du -B human` is
    // `-h`. An ambiguous or unknown name falls through to the numeric branch.
    const NAMES: [(&str, Human); 2] = [
        (
            "human-readable",
            Human {
                autoscale: true,
                si: true,
                base1024: true,
                group: false,
                b_suffix: false,
            },
        ),
        (
            "si",
            Human {
                autoscale: true,
                si: true,
                base1024: false,
                group: false,
                b_suffix: false,
            },
        ),
    ];
    if let Ok(h) = argmatch(spec, &NAMES) {
        return (
            1,
            Human {
                group: human.group,
                ..h
            },
            None,
        );
    }
    let p = xstrtol(spec, BLOCK_SUFFIXES, false);
    if let Some(e) = p.err {
        // `humblock` sets `*options = 0` and returns the bit (human.c:441-445); the value
        // stays whatever `xstrtoumax` stored, which is what `human_options` then tests.
        return (
            if matches!(e, NumErr::Invalid) {
                0
            } else {
                p.value.max(0) as u64
            },
            Human::default(),
            Some(e),
        );
    }
    if p.bare_suffix {
        // human.c:446-455: a spec with no digit before its suffix prints with that suffix
        human.si = true;
        if spec.ends_with('B') {
            human.b_suffix = true;
        }
        if !spec.ends_with('B') || spec.ends_with("iB") {
            human.base1024 = true;
        }
    }
    (u64::try_from(p.value).unwrap_or(u64::MAX), human, None)
}

/// The starting `human_output_opts`/`output_block_size`: `human_options
/// (getenv ("DU_BLOCK_SIZE"), …)` (`du.c:750`), which itself falls back to `BLOCK_SIZE`
/// and `BLOCKSIZE` (`human.c:419-421`) and then to `DEFAULT_BLOCK_SIZE`
/// (`human.h:33`, `POSIXLY_CORRECT ? 512 : 1024` — measured: `POSIXLY_CORRECT=1 du a`
/// is `du --block-size=512 a`). A bad environment value is ignored: its error is not
/// checked.
fn env_format(ctx: &ParseCtx) -> BlockFormat {
    let dflt = if ctx.env_str("POSIXLY_CORRECT").is_some() {
        512
    } else {
        1024
    };
    for k in ["DU_BLOCK_SIZE", "BLOCK_SIZE", "BLOCKSIZE"] {
        if let Some(v) = ctx.env_str(k) {
            let (b, h, _) = humblock(&v);
            // the `*block_size == 0` case of `human_options` leaves the default
            return BlockFormat {
                block_size: if b == 0 { dflt } else { b },
                human: if b == 0 { Human::default() } else { h },
            };
        }
    }
    BlockFormat {
        block_size: dflt,
        ..BlockFormat::default()
    }
}

/// `xstrtoimax (…, "kKmMGTPEZYRQ0")` for `-t`, plus du's own `-0` refusal
/// (`du.c:838-851`). The value messages are `xstrtol-error.c`'s, which quote the value
/// with plain `'`, not `quote()`, and name the option as getopt matched it (`opt`).
/// The `-0` refusal is not one of those: `du.c:845-849` calls `error (EXIT_FAILURE, 0,
/// _("invalid --threshold argument '-0'"))` (848) with a literal string, so the line is
/// fixed — the long name and '-0' whatever was typed (`-0K`, `-00`, `-0x0`) and whatever
/// short or long spelling got there. Measured, GNU 9.4, for all six spellings.
fn threshold(v: &str, opt: &str) -> Result<i64, String> {
    let p = xstrtol(v, THRESHOLD_SUFFIXES, true);
    if let Some(e) = p.err {
        return Err(size_msg(opt, v, e));
    }
    let Ok(n) = i64::try_from(p.value) else {
        return Err(size_msg(opt, v, NumErr::Overflow));
    };
    if n == 0 && v.starts_with('-') {
        return Err("invalid --threshold argument '-0'".into()); // du.c:848, a fixed string
    }
    Ok(n)
}

/// `xstrtol_error`'s three messages (xstrtol-error.c:62-73).
fn size_msg(opt: &str, value: &str, e: NumErr) -> String {
    match e {
        NumErr::Invalid => format!("invalid {opt} argument '{value}'"),
        NumErr::InvalidSuffix => format!("invalid suffix in {opt} argument '{value}'"),
        NumErr::Overflow => format!("{opt} argument '{value}' too large"),
    }
}

/// Which name the `-B`/`-t` message uses: `xstrtol-error.c:66-77` prints `-B` when getopt
/// matched the short option (`oi` stays `-1`) and `--block-size` when it matched the long
/// one. clap reports both under one id, so the raw arguments say which was which — and
/// they must be read the way `getopt_long` reads them: a token is an occurrence only where
/// the loop REACHES it, so the value of an earlier option is not one (`-d -t --threshold=x`
/// refuses `-d`'s value `-t` and then names `--threshold`), and the first character of a
/// cluster that takes a value ends that cluster (`-tB` is `-t` with the value `B`).
struct OptNames<'a> {
    /// The arguments as the user typed them.
    args: &'a [OsString],
    /// The two spellings of the one option being named.
    short: char,
    short_name: &'static str,
    long: &'static str,
    /// Which occurrence is being named.
    at: usize,
}

impl<'a> OptNames<'a> {
    /// `short` is the single-letter option and `short_name` its spelling in a message.
    fn new(
        args: &'a [OsString],
        short: char,
        short_name: &'static str,
        long: &'static str,
    ) -> OptNames<'a> {
        OptNames {
            args,
            short,
            short_name,
            long,
            at: 0,
        }
    }

    /// The name of the next occurrence, or the short form when this walk reaches no
    /// such occurrence. Built on demand: only a REFUSED value asks, so a normal run
    /// builds no option table.
    fn next(&mut self) -> &'static str {
        let n = self
            .names()
            .get(self.at)
            .copied()
            .unwrap_or(self.short_name);
        self.at += 1;
        n
    }

    /// The name of every occurrence of this option, in the order `getopt_long` reaches
    /// them. The questions are the core's own option model (`crates/gvnix-applet-api/
    /// src/getopt.rs`: `OptTable::short`, `OptTable::lookup_long` — what `check_at`
    /// and `check_all` use), so this walk cannot disagree with the core about which
    /// token is which option.
    fn names(&self) -> Vec<&'static str> {
        use gvnix_applet_api::getopt::{LongMatch, OptTable, ValueKind};
        let t = OptTable::new(&command());
        let mut out: Vec<&'static str> = Vec::new();
        let mut i = 0;
        while i < self.args.len() {
            let tok = &self.args[i];
            i += 1;
            let raw = tok.to_string_lossy().into_owned(); // lint: allow(lossy) an option name is ASCII: a non-UTF8 token matches none
            if raw == "--" {
                break; // the operand list (`du.c:1013` walks those; getopt reads no option)
            }
            if !raw.starts_with("-") || raw == "-" {
                continue; // an operand
            }
            if raw.starts_with("--") {
                let body = raw.strip_prefix("--").unwrap_or(raw.as_str());
                let name = body.split('=').next().unwrap_or("");
                if let LongMatch::Found(full, kind) = t.lookup_long(name) {
                    if full == self.long.strip_prefix("--").unwrap_or(self.long) {
                        out.push(self.long);
                    }
                    // `--opt=v` carries its value; `--opt v` takes the next word
                    if matches!(kind, ValueKind::Required) && !body.contains("=") {
                        i += 1;
                    }
                }
                continue;
            }
            let cluster = raw.strip_prefix("-").unwrap_or(raw.as_str());
            for (k, c) in cluster.chars().enumerate() {
                match t.short(c) {
                    Some(ValueKind::Required) | Some(ValueKind::Optional) => {
                        if c == self.short {
                            out.push(self.short_name);
                        }
                        // the rest of the cluster is this option's value; with nothing
                        // after it, the next token is
                        if k + 1 == cluster.chars().count() {
                            i += 1;
                        }
                        break;
                    }
                    Some(ValueKind::None) | None => continue, // glibc reports a bad character and reads on
                }
            }
        }
        out
    }
}

/// `--time-style` (`du.c:957-992`): a `+FORMAT`, one of the three ISO styles, or the
/// `TIME_STYLE` environment with GNU's `posix-`, newline and `locale` quirks.
fn resolve_time_style(given: Option<&str>, env: Option<String>) -> Result<String, String> {
    let style = match given {
        Some(s) => s.to_string(),
        None => {
            let mut e = match env {
                None => return Ok(LONG_ISO.to_string()),
                Some(e) => e,
            };
            if e.is_empty() {
                return Ok(LONG_ISO.to_string());
            }
            while let Some(rest) = e.strip_prefix("posix-") {
                e = rest.to_string();
            }
            if e.starts_with('+') {
                // ignore anything after a newline, for compatibility with ls
                e = e.split('\n').next().unwrap_or("").to_string();
            } else if e == "locale" {
                e = "long-iso".to_string();
            }
            e
        }
    };
    if let Some(fmt) = style.strip_prefix('+') {
        return Ok(fmt.to_string());
    }
    match argmatch(&style, TIME_STYLE_ARGS) {
        Ok(f) => Ok((*f).to_string()),
        Err(amb) => Err(argmatch_msg("time style", &style, amb, TIME_STYLE_ARGS)),
    }
}

const LONG_ISO: &str = "%Y-%m-%d %H:%M";

pub fn parse(m: &ArgMatches, ctx: &ParseCtx) -> Result<DuArgs, UsageError> {
    let operands: Vec<OsString> = m
        .get_many::<OsString>(OPERANDS)
        .map(|v| v.cloned().collect())
        .unwrap_or_default();
    let ids = [
        ALL,
        APPARENT_SIZE,
        BLOCK_SIZE,
        BYTES,
        COUNT_LINKS,
        DEREFERENCE,
        DEREFERENCE_ARGS,
        EXCLUDE,
        EXCLUDE_FROM,
        FILES0_FROM,
        HUMAN_READABLE,
        INODES,
        SI,
        MAX_DEPTH,
        NULL,
        NO_DEREFERENCE,
        ONE_FILE_SYSTEM,
        SEPARATE_DIRS,
        SUMMARIZE,
        TOTAL,
        THRESHOLD,
        TIME,
        TIME_STYLE,
        BLOCK_SIZE_1K,
        BLOCK_SIZE_1M,
    ];
    let ev = events(m, &ids);
    let mut bnames = OptNames::new(&ctx.args, 'B', "-B", "--block-size");
    let mut tnames = OptNames::new(&ctx.args, 't', "-t", "--threshold");
    // api-0.80: `OPTIONS_IN_ORDER` (04 §2, "Value errors before a later getopt error").
    // With `options_cut` these arguments end at the option the core's getopt check failed
    // on (`crates/gvnix-applet-api/src/registry.rs:341-360`), and an error returned here
    // is what the user sees: glibc reports a getopt error when its loop *reaches* that
    // option, and `du.c` checks its option values *inside* the same loop (the switch
    // `du.c:759-923` of the `while (true) { getopt_long … }` at 752-924), so its own
    // message comes first. Everything the reference checks *after* its loop
    // (`du.c:926-1042`: the `if (!ok) usage` and the operand and conflict checks) is
    // skipped here — the core prints its getopt error when this parse answers `Ok`.
    // NOTES.md, "In-loop and post-loop checks", is the full list; the branches below
    // sit exactly where `du.c` runs the checks.
    let cut = ctx.options_cut;
    // api-0.81: `GETOPT_CONTINUES` (04 §2, "Option loops that go on after getopt errors").
    // The switch's `default:` is `ok = false` (du.c:921-922), not `usage (EXIT_FAILURE)`,
    // so the reference reports EVERY error its loop meets and closes the run once after
    // the loop with `if (!ok) usage (EXIT_FAILURE)` (du.c:926-927). On a cut this walk
    // therefore collects every message the loop printed for exactly these arguments, in
    // order, and returns them as one `UsageError::chain`:
    //   * a check made with `error (0, 0, …)` where the loop goes on (`case 'd'`,
    //     du.c:818-820) is pushed as `UsageError::deferred(msg)` and the walk goes on;
    //   * a check that ends the run there — `xstrtol_fatal` (du.c:843-844, 861-862 →
    //     xstrtol-error.c:75), `-t`'s `error (EXIT_FAILURE, …)` for `-0` (du.c:845-849),
    //     `XARGMATCH`'s `usage (EXIT_FAILURE)` (du.c:907-908) — is pushed as
    //     `UsageError::fatal(msg, 1)` / `UsageError::new(msg).with_code(1)` and the WALK
    //     stops there, as GNU leaves the loop there; the chain is the code after the loop.
    // The WHOLE chain is returned for every cut: the core calls this parse on longer and
    // longer prefixes and prints only what the next answer adds
    // (`crates/gvnix-applet-api/src/registry.rs:284-330`). NOTES.md, "Deferred and fatal
    // checks on a cut", is the full list.
    let mut cut_errors: Vec<UsageError> = Vec::new();

    let BlockFormat {
        block_size: mut block,
        mut human,
    } = env_format(ctx);
    let mut a = DuArgs {
        all: false,
        summarize: false,
        total: false,
        separate_dirs: false,
        count_links: false,
        one_file_system: false,
        deref: Deref::Never,
        inodes: false,
        null: false,
        apparent_size: false,
        max_depth: None,
        threshold: None,
        time: None,
        time_format: String::new(),
        files0_from: None,
        tz: ctx.tz(),
        fmt: BlockFormat {
            block_size: 1024,
            ..BlockFormat::default()
        },
        steps: Vec::new(),
        operands,
    };
    let mut steps: Vec<Step> = Vec::new();
    // `-d`'s value as parsed: it is only compared, but its message prints the number
    let mut depth_given: Option<i128> = None;
    let mut style_given: Option<String> = None;

    for (_, id, v) in ev {
        let raw = v.unwrap_or_default();
        match id {
            ALL => a.all = true,
            APPARENT_SIZE => a.apparent_size = true,
            BYTES => {
                // `case 'b': apparent_size = true; human_output_opts = 0; output_block_size = 1`
                a.apparent_size = true;
                human = Human::default();
                block = 1;
            }
            HUMAN_READABLE => {
                human = Human {
                    autoscale: true,
                    si: true,
                    base1024: true,
                    ..Human::default()
                };
                block = 1;
            }
            SI => {
                human = Human {
                    autoscale: true,
                    si: true,
                    ..Human::default()
                };
                block = 1;
            }
            BLOCK_SIZE_1K => {
                human = Human::default();
                block = 1024;
            }
            BLOCK_SIZE_1M => {
                human = Human::default();
                block = 1024 * 1024;
            }
            BLOCK_SIZE => {
                let spec = os(&raw);
                let opt = bnames.next();
                let (b, h, e) = humblock(&spec);
                // `human_options` turns a zero block size into the default and the INVALID
                // bit; du then exits through `xstrtol_fatal` (du.c:861-866).
                let bad = e.or(if b == 0 { Some(NumErr::Invalid) } else { None });
                if let Some(e) = bad {
                    let msg = size_msg(opt, &spec, e);
                    if cut {
                        // FATAL: `xstrtol_fatal` (du.c:861-862 → xstrtol-error.c:75)
                        // ends the run inside the loop: one line, exit 1, no `Try` line.
                        // The walk stops with it as the last item of the chain, after any
                        // deferred line the loop made first (`du -d x -B y` prints both,
                        // no `Try`).
                        cut_errors.push(UsageError::fatal(msg, 1));
                        break;
                    }
                    steps.push(Step::Die(msg));
                    break;
                }
                block = b;
                human = h;
            }
            TOTAL => a.total = true,
            COUNT_LINKS => a.count_links = true,
            NULL => a.null = true,
            SEPARATE_DIRS => a.separate_dirs = true,
            SUMMARIZE => a.summarize = true,
            ONE_FILE_SYSTEM => a.one_file_system = true,
            NO_DEREFERENCE => a.deref = Deref::Never,
            DEREFERENCE => a.deref = Deref::All,
            DEREFERENCE_ARGS => a.deref = Deref::Args,
            INODES => a.inodes = true,
            MAX_DEPTH => {
                let text = os(&raw);
                let p = xstrtol(&text, "", true);
                if p.err.is_some() {
                    let msg = format!("invalid maximum depth {}", q(&text));
                    if cut {
                        // DEFERRED: `error (0, 0, "invalid maximum depth %s")` and `ok
                        // = false` (du.c:818-820) — the reference prints its line and
                        // KEEPS READING its options. No `Try` line is carried here: the
                        // one `usage (EXIT_FAILURE)` after the loop (du.c:926-927) is
                        // the core's, printed after the last error that loop meets
                        // (`GETOPT_CONTINUES`, api-0.81).
                        cut_errors.push(UsageError::deferred(msg));
                        continue;
                    }
                    steps.push(Step::Say(msg));
                    continue;
                }
                depth_given = Some(p.value);
                a.max_depth = u64::try_from(p.value)
                    .ok()
                    .and_then(|v| usize::try_from(v).ok());
            }
            THRESHOLD => {
                let text = os(&raw);
                let opt = tnames.next();
                match threshold(&text, opt) {
                    Ok(n) => a.threshold = Some(n),
                    Err(msg) => {
                        if cut {
                            // FATAL either way: `xstrtol_fatal` (du.c:843-844) or the
                            // `-0` `error (EXIT_FAILURE, …)` (du.c:845-849, the string is
                            // the literal at 848) — both end the run inside the loop,
                            // one line and no `Try`. The walk stops with it as the last
                            // item of the chain.
                            cut_errors.push(UsageError::fatal(msg, 1));
                            break;
                        }
                        steps.push(Step::Die(msg));
                        break;
                    }
                }
            }
            EXCLUDE => steps.push(Step::AddPattern(raw.as_encoded_bytes().to_vec())),
            EXCLUDE_FROM => steps.push(Step::ReadExclude(raw)),
            FILES0_FROM => a.files0_from = Some(raw),
            TIME => {
                a.time = Some(TimeField::Mtime);
                if raw.as_encoded_bytes() != NO_VALUE.as_bytes() {
                    let text = os(&raw);
                    match argmatch(&text, TIME_ARGS) {
                        Ok(t) => a.time = Some(t),
                        Err(amb) => {
                            // FATAL: `XARGMATCH ("--time", …)` (du.c:907-908) ends through
                            // `usage (EXIT_FAILURE)` INSIDE the loop — the message, the
                            // list, the `Try` line, exit 1 — so the walk stops with it as
                            // the last item of the chain, after any deferred line the loop
                            // printed before it.
                            let msg = argmatch_msg("--time", &text, amb, TIME_ARGS);
                            if cut {
                                cut_errors.push(UsageError::new(msg).with_code(1));
                                break;
                            }
                            steps.push(Step::DieTry(msg));
                            break;
                        }
                    }
                }
            }
            TIME_STYLE => style_given = Some(os(&raw)),
            _ => {}
        }
    }
    if cut {
        // The reference's loop ends at du.c:924. Everything after it — `if (!ok) usage
        // (EXIT_FAILURE)` (926-927), the `-a`/`-s` and `-s`/`-d` conflicts (929-945),
        // the `--inodes` warning (951-957), the `time style` argmatch (962-1000), the
        // operand comparison behind `optind` (1013-1042) — is reached only after
        // getopt reads the remaining options, so under a cut this parse answers for
        // none of it; the core prints its own getopt error instead
        // (`registry.rs:344-360`). What it prints BEFORE that is the whole chain of
        // what this loop did for these arguments, in order (`UsageError::chain`), one
        // `Try` line for the whole run; a chain ending in a fatal check stands alone.
        if let Some(e) = UsageError::chain(cut_errors) {
            return Err(e);
        }
        return Ok(a);
    }

    steps.push(Step::EndLoop);

    if a.all && a.summarize {
        steps.push(Step::DieTry(
            "cannot both summarize and show all entries".to_string(),
        ));
    }
    if a.summarize {
        if let Some(d) = depth_given {
            if d == 0 {
                steps.push(Step::Warn(
                    "warning: summarizing is the same as using --max-depth=0".to_string(),
                ));
            } else {
                steps.push(Step::DieTry(format!(
                    "warning: summarizing conflicts with --max-depth={d}"
                )));
            }
        }
        a.max_depth = Some(0);
    }
    if a.inodes {
        if a.apparent_size {
            steps.push(Step::Warn(
                "warning: options --apparent-size and -b are ineffective with --inodes".to_string(),
            ));
        }
        // `du.c:953`: `output_block_size = 1`, the option bits unchanged
        block = 1;
    }
    if a.time.is_some() {
        match resolve_time_style(style_given.as_deref(), ctx.env_str("TIME_STYLE")) {
            Ok(f) => a.time_format = f,
            Err(msg) => steps.push(Step::DieTry(msg)),
        }
    }
    if let Some(f) = a.files0_from.clone() {
        if let Some(extra) = a.operands.first() {
            // `du.c:1005-1010`: the message, then `usage (EXIT_FAILURE)`
            steps.push(Step::DieTry(format!(
                "extra operand {}\nfile operands cannot be combined with --files0-from",
                q(&os(extra))
            )));
        }
        if f != "-" {
            steps.push(Step::OpenFiles0(f));
        }
    }
    a.fmt = BlockFormat {
        block_size: block,
        human,
    };
    a.steps = steps;
    Ok(a)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// `parse()` through `command()`, as the core would run it.
    fn p(argv: &[&str]) -> DuArgs {
        parse(&matches_for(argv), &ctx_for(argv)).expect("parse")
    }

    /// `parse()` with these environment variables.
    fn pe(argv: &[&str], env: &[(&str, &str)]) -> DuArgs {
        let mut e: BTreeMap<OsString, OsString> = BTreeMap::new();
        for (k, v) in env {
            e.insert((*k).into(), (*v).into());
        }
        let ctx = ParseCtx {
            prog: "du".into(),
            args: argv.iter().map(OsString::from).collect(),
            env: e,
            ..Default::default()
        };
        parse(&matches_for(argv), &ctx).expect("parse")
    }

    /// The messages GNU would print during its option loop, in order.
    fn msgs(argv: &[&str]) -> Vec<String> {
        p(argv)
            .steps
            .iter()
            .filter_map(|s| match s {
                Step::Say(m) | Step::Die(m) | Step::DieTry(m) | Step::Warn(m) => Some(m.clone()),
                _ => None,
            })
            .collect()
    }

    /// Every flag of the card's §2 is in `command()`, in GNU's `long_options` order
    /// (`du.c:215-241`) — the order the core's ambiguity list prints in.
    #[test]
    fn the_options_are_gnu_names_in_gnu_order() {
        let longs: Vec<String> = command()
            .get_arguments()
            .filter_map(|a| a.get_long().map(str::to_string))
            .collect();
        let want = [
            "all",
            "apparent-size",
            "block-size",
            "bytes",
            "count-links",
            "dereference",
            "dereference-args",
            "exclude",
            "exclude-from",
            "files0-from",
            "human-readable",
            "inodes",
            "si",
            "max-depth",
            "null",
            "no-dereference",
            "one-file-system",
            "separate-dirs",
            "summarize",
            "total",
            "threshold",
            "time",
            "time-style",
            "help",
            "version",
        ];
        assert_eq!(longs, want);
    }

    #[test]
    fn the_short_flags_are_gnus() {
        let shorts: Vec<char> = command()
            .get_arguments()
            .filter_map(|a| a.get_short_and_visible_aliases())
            .flatten()
            .collect();
        for c in [
            'a', 'b', 'c', 'd', 'h', 'k', 'l', 'm', 's', 'x', '0', 'L', 'P', 'H', 'D', 'S', 'B',
            't', 'X',
        ] {
            assert!(shorts.contains(&c), "-{c} is not declared");
        }
    }

    #[test]
    fn one_flag_per_row_of_the_card() {
        let a = p(&[]);
        assert!(!a.all && !a.summarize && !a.total && !a.separate_dirs);
        assert!(!a.count_links && !a.one_file_system && !a.inodes && !a.null);
        assert!(!a.apparent_size);
        assert_eq!(a.deref, Deref::Never);
        assert_eq!(a.operands, Vec::<OsString>::new());
        assert_eq!(a.max_depth, None);
        assert_eq!(a.threshold, None);
        assert_eq!(a.time, None);
        assert_eq!(a.files0_from, None);
        // `-a, --all`
        let a = p(&["-a"]);
        assert!(a.all);
        assert!(p(&["--all"]).all);
        // `-s, --summarize`
        assert!(p(&["-s"]).summarize);
        assert!(p(&["--summarize"]).summarize);
        // `-c, --total`
        assert!(p(&["-c"]).total);
        // `-h, --human-readable, --si`
        assert!(p(&["-h"]).fmt.human.autoscale);
        let si = p(&["--si"]).fmt;
        assert!(si.human.autoscale && !si.human.base1024);
        assert!(p(&["-h"]).fmt.human.base1024);
        // `-k`, `-m`, `-B`, `--block-size`
        assert_eq!(p(&["-k"]).fmt.block_size, 1024);
        assert_eq!(p(&["-m"]).fmt.block_size, 1024 * 1024);
        assert_eq!(p(&["-B", "512"]).fmt.block_size, 512);
        assert_eq!(p(&["--block-size=7"]).fmt.block_size, 7);
        // `-b, --bytes` is `--apparent-size --block-size=1`
        let b = p(&["-b"]);
        assert!(b.apparent_size);
        assert_eq!(b.fmt.block_size, 1);
        // `--apparent-size` alone keeps the block size
        let a = p(&["--apparent-size"]);
        assert!(a.apparent_size);
        assert_eq!(a.fmt.block_size, 1024);
        // `-d, --max-depth`
        assert_eq!(p(&["-d", "3"]).max_depth, Some(3));
        assert_eq!(p(&["--max-depth=0"]).max_depth, Some(0));
        // `-x, --one-file-system`
        assert!(p(&["-x"]).one_file_system);
        // `-L`, `-P`, `-H`, `-D`
        assert_eq!(p(&["-L"]).deref, Deref::All);
        assert_eq!(p(&["-P"]).deref, Deref::Never);
        assert_eq!(p(&["-H"]).deref, Deref::Args);
        assert_eq!(p(&["-D"]).deref, Deref::Args);
        // `--exclude`, `-X`
        assert_eq!(
            p(&["--exclude=a"]).steps,
            [Step::AddPattern(b"a".to_vec()), Step::EndLoop]
        );
        assert_eq!(
            p(&["-X", "f"]).steps,
            [Step::ReadExclude("f".into()), Step::EndLoop]
        );
        // `-t, --threshold`
        assert_eq!(p(&["-t", "1K"]).threshold, Some(1024));
        assert_eq!(p(&["-t", "-1K"]).threshold, Some(-1024));
        // `--time[=WORD]`, `--time-style`
        assert_eq!(p(&["--time"]).time, Some(TimeField::Mtime));
        assert_eq!(p(&["--time=atime"]).time, Some(TimeField::Atime));
        assert_eq!(p(&["--time=use"]).time, Some(TimeField::Atime));
        assert_eq!(p(&["--time=status"]).time, Some(TimeField::Ctime));
        assert_eq!(p(&["--time"]).time_format, "%Y-%m-%d %H:%M");
        assert_eq!(p(&["--time", "--time-style=iso"]).time_format, "%Y-%m-%d");
        // `-0, --null`
        assert!(p(&["-0"]).null);
        // `--inodes`
        assert!(p(&["--inodes"]).inodes);
        // `-l, --count-links`
        assert!(p(&["-l"]).count_links);
        // `--files0-from=F`
        assert_eq!(
            p(&["--files0-from=l"]).files0_from.as_deref(),
            Some(OsStr::new("l"))
        );
        // the operands, in order, whatever their shape
        assert_eq!(
            p(&["a", "-x", "b"]).operands,
            ["a", "b"].map(OsString::from).to_vec()
        );
        assert_eq!(p(&["--"]).operands, Vec::<OsString>::new());
        assert_eq!(
            p(&["--", "-a"]).operands,
            ["-a"].map(OsString::from).to_vec()
        );
    }

    /// `--time=WORD` is an `optional_argument`: only `=` attaches it, so `--time atime`
    /// leaves `atime` as an operand (measured against GNU).
    #[test]
    fn an_optional_argument_only_attaches_with_equals() {
        let a = p(&["--time", "atime"]);
        assert_eq!(a.time, Some(TimeField::Mtime));
        assert_eq!(a.operands, ["atime"].map(OsString::from).to_vec());
    }

    #[test]
    fn the_last_of_each_group_wins() {
        // the size format (`human_output_opts` overwritten by each option)
        assert!(!p(&["-h", "--si"]).fmt.human.base1024);
        assert!(p(&["--si", "-h"]).fmt.human.base1024);
        assert_eq!(p(&["-m", "-k"]).fmt.block_size, 1024);
        assert_eq!(p(&["-k", "-m"]).fmt.block_size, 1024 * 1024);
        // `-b` sets `--apparent-size` and keeps it after a later block size (measured:
        // `du -b -m` prints apparent sizes in MiB)
        let a = p(&["-b", "-m"]);
        assert!(a.apparent_size);
        assert_eq!(a.fmt.block_size, 1024 * 1024);
        // and the reverse: a later `-b` replaces the block size
        let a = p(&["-m", "-b"]);
        assert!(a.apparent_size);
        assert_eq!(a.fmt.block_size, 1);
        // `-B K` and friends print the suffix they stand for (`human_B`, `human_SI`)
        let a = p(&["-B", "K"]);
        assert_eq!(a.fmt.block_size, 1024);
        assert!(a.fmt.human.si && a.fmt.human.base1024);
        let a = p(&["-B", "KiB"]);
        assert!(a.fmt.human.b_suffix);
        // `-h` after `-B 1K` does not undo the block size: autoscale resets it to 1
        let a = p(&["-B", "1K", "-h"]);
        assert!(a.fmt.human.autoscale);
        assert_eq!(a.fmt.block_size, 1);
        // which links are followed
        assert_eq!(p(&["-L", "-P"]).deref, Deref::Never);
        assert_eq!(p(&["-P", "-L"]).deref, Deref::All);
        assert_eq!(p(&["-H", "-L"]).deref, Deref::All);
        // the threshold and the depth: the last value
        assert_eq!(p(&["-d", "1", "-d", "2"]).max_depth, Some(2));
        assert_eq!(p(&["-t", "1", "-t", "2"]).threshold, Some(2));
        // `--time` twice is not an error; the last word wins
        let a = p(&["--time=ctime", "--time"]);
        assert_eq!(a.time, Some(TimeField::Mtime));
    }

    #[test]
    fn summarize_is_max_depth_zero_with_gnu_s_two_messages() {
        // `du.c:918-920` and `810-830`
        assert_eq!(p(&["-s"]).max_depth, Some(0));
        assert_eq!(
            msgs(&["-s", "-d", "0", "d"]),
            ["warning: summarizing is the same as using --max-depth=0"]
        );
        assert_eq!(
            msgs(&["-s", "-d", "1", "d"]),
            ["warning: summarizing conflicts with --max-depth=1"]
        );
        // both come after `EndLoop`, which is where `if (!ok) usage (EXIT_FAILURE)` sits:
        // a failed `-X` file ends the run before them (`du-err-x-before-summarize`)
        assert!(matches!(
            p(&["-s", "-d", "1", "d"]).steps.as_slice(),
            [Step::EndLoop, Step::DieTry(_)]
        ));
        assert!(matches!(
            p(&["-s", "-d", "0", "d"]).steps.as_slice(),
            [Step::EndLoop, Step::Warn(_)]
        ));
        assert_eq!(
            msgs(&["-a", "-s"]),
            ["cannot both summarize and show all entries"]
        );
    }

    #[test]
    fn inodes_resets_the_block_size_and_warns_about_apparent_size() {
        // `du.c:953`
        let a = p(&["--inodes", "-B", "1K"]);
        assert_eq!(a.fmt.block_size, 1);
        assert_eq!(
            msgs(&["--apparent-size", "--inodes"]),
            ["warning: options --apparent-size and -b are ineffective with --inodes"]
        );
        assert_eq!(
            msgs(&["-b", "--inodes"]),
            ["warning: options --apparent-size and -b are ineffective with --inodes"]
        );
        assert_eq!(msgs(&["--inodes"]), Vec::<String>::new());
    }

    /// `-d` uses `xstrtoimax` with no suffix list, `-t` and `-B` their own lists; the
    /// messages are xstrtol-error.c's, naming the option as it was written — with one
    /// exception: `du.c:848`'s own `-0` refusal, which is a fixed string.
    #[test]
    fn the_three_number_options_have_three_different_rules() {
        assert_eq!(msgs(&["-d", "1K"]), ["invalid maximum depth ‘1K’"]);
        assert_eq!(msgs(&["-d", "x"]), ["invalid maximum depth ‘x’"]);
        assert_eq!(msgs(&["-d", "09"]), ["invalid maximum depth ‘09’"]);
        // `-t` reads `kKmMGTPEZYRQ0` but not `-B`'s `eEgGpPyY…`
        assert_eq!(p(&["-t", "1K"]).threshold, Some(1024));
        assert_eq!(p(&["-t", "1KD"]).threshold, Some(1000));
        assert_eq!(msgs(&["-t", "1g"]), ["invalid suffix in -t argument '1g'"]);
        assert_eq!(msgs(&["-t", "1e"]), ["invalid suffix in -t argument '1e'"]);
        // `-0` is not xstrtol-error.c's line: `error (EXIT_FAILURE, 0, _("invalid --threshold
        // argument '-0'"))` (du.c:845-849) is literal, so it names `--threshold` and '-0'
        // for every value that parses to a negative zero and every spelling (measured for
        // all six, GNU 9.4, LC_ALL=C.UTF-8)
        const NEG0: &str = "invalid --threshold argument '-0'";
        for v in ["-0", "-0K", "-00", "-0x0"] {
            assert_eq!(msgs(&["-t", v]), [NEG0], "-t {v}");
        }
        for argv in [&["--threshold=-0"][..], &["--threshold", "-0"][..]] {
            assert_eq!(msgs(argv), [NEG0], "{argv:?}");
        }
        assert_eq!(msgs(&["-t", "x"]), ["invalid -t argument 'x'"]);
        assert_eq!(msgs(&["-t", "1Y"]), ["-t argument '1Y' too large"]);
        // `-B` reads base 0 and its own suffix list; a zero is invalid whatever followed
        assert_eq!(p(&["-B", "010"]).fmt.block_size, 8);
        assert_eq!(p(&["-B", "1g"]).fmt.block_size, 1 << 30);
        assert_eq!(msgs(&["-B", "x"]), ["invalid -B argument 'x'"]);
        assert_eq!(msgs(&["-B", "0K"]), ["invalid -B argument '0K'"]);
        assert_eq!(msgs(&["-B", "1b"]), ["invalid suffix in -B argument '1b'"]);
        assert_eq!(msgs(&["-B", "1Y"]), ["-B argument '1Y' too large"]);
        // the long form names itself
        assert_eq!(
            msgs(&["--block-size=1fb"]),
            ["invalid suffix in --block-size argument '1fb'"]
        );
        assert_eq!(
            msgs(&["--threshold=x"]),
            ["invalid --threshold argument 'x'"]
        );
        // a memory-free huge value: refused, not attempted (`08 §2`)
        let huge = "9".repeat(100);
        assert_eq!(
            msgs(&["-B", &huge]),
            [format!("-B argument '{huge}' too large")]
        );
    }

    /// `--time=WORD` and `--time-style=STYLE` are `argmatch`s: an unambiguous prefix is
    /// enough, an ambiguous or unknown one lists the possible values (du.c:884-899).
    #[test]
    fn argmatch_accepts_a_prefix_and_lists_what_it_offers() {
        assert_eq!(p(&["--time=a"]).time, Some(TimeField::Atime));
        assert_eq!(p(&["--time=st"]).time, Some(TimeField::Ctime));
        let first = |argv: &[&str]| msgs(argv).first().cloned().unwrap_or_default();
        let m = first(&["--time=bogus"]);
        assert!(
            m.starts_with("invalid argument ‘bogus’ for ‘--time’"),
            "{m}"
        );
        assert!(m.contains("atime"), "{m}");
        assert!(m.contains("status"), "{m}");
        let m = first(&["--time", "--time-style=banana", "d"]);
        assert!(
            m.starts_with("invalid argument ‘banana’ for ‘time style’"),
            "{m}"
        );
        assert!(m.contains("full-iso"), "{m}");
        // an empty *style* is ambiguous: every style matches it (`du-err-time-style-*`)
        let m = first(&["--time", "--time-style=", "d"]);
        assert!(
            m.starts_with("ambiguous argument ‘’ for ‘time style’"),
            "{m}"
        );
        // and an empty *word* is the same for `--time`
        let m = first(&["--time=", "d"]);
        assert!(m.starts_with("ambiguous argument ‘’ for ‘--time’"), "{m}");
    }

    /// `TIME_STYLE` is read with GNU's three quirks (du.c:899, `localtz`/`get_time_format`).
    #[test]
    fn the_time_style_environment_follows_gnu() {
        assert_eq!(
            pe(&["--time"], &[("TIME_STYLE", "full-iso")]).time_format,
            "%Y-%m-%d %H:%M:%S.%N %z"
        );
        // a `posix-` prefix is ignored
        assert_eq!(
            pe(&["--time"], &[("TIME_STYLE", "posix-iso")]).time_format,
            "%Y-%m-%d"
        );
        // everything after a newline is cut
        assert_eq!(
            pe(&["--time"], &[("TIME_STYLE", "+%Y\nrest")]).time_format,
            "%Y"
        );
        // `locale` falls back to the default; the command line wins over the environment
        assert_eq!(
            pe(&["--time"], &[("TIME_STYLE", "locale")]).time_format,
            "%Y-%m-%d %H:%M"
        );
        assert_eq!(
            pe(
                &["--time", "--time-style=iso"],
                &[("TIME_STYLE", "full-iso")]
            )
            .time_format,
            "%Y-%m-%d"
        );
        // a custom `+FORMAT` is passed through as strftime's
        assert_eq!(
            pe(&["--time", "--time-style=+%Y__%H"], &[]).time_format,
            "%Y__%H"
        );
        // and an invalid one is only reported when a time is asked for
        assert_eq!(
            pe(&["-s"], &[("TIME_STYLE", "banana")]).steps,
            [Step::EndLoop]
        );
    }

    /// `human_options (getenv ("DU_BLOCK_SIZE"))`, then `BLOCK_SIZE`, then `BLOCKSIZE`,
    /// then `DEFAULT_BLOCK_SIZE` (`human.h:33`).
    #[test]
    fn the_block_size_environment_is_a_priority_chain() {
        assert_eq!(p(&[]).fmt.block_size, 1024);
        assert_eq!(pe(&[], &[("POSIXLY_CORRECT", "1")]).fmt.block_size, 512);
        assert_eq!(pe(&[], &[("BLOCKSIZE", "7")]).fmt.block_size, 7);
        assert_eq!(
            pe(&[], &[("BLOCK_SIZE", "3"), ("BLOCKSIZE", "7")])
                .fmt
                .block_size,
            3
        );
        assert_eq!(
            pe(&[], &[("DU_BLOCK_SIZE", "5"), ("BLOCK_SIZE", "3")])
                .fmt
                .block_size,
            5
        );
        // an unusable value stops the chain and leaves the default (human.c:419-431)
        assert_eq!(
            pe(&[], &[("DU_BLOCK_SIZE", "invalid"), ("BLOCK_SIZE", "1")])
                .fmt
                .block_size,
            1024
        );
        assert_eq!(
            pe(&[], &[("DU_BLOCK_SIZE", "0"), ("BLOCK_SIZE", "1")])
                .fmt
                .block_size,
            1024
        );
        // and `-B` on the command line overrides all of it
        assert_eq!(
            pe(&["-B", "9"], &[("DU_BLOCK_SIZE", "5")]).fmt.block_size,
            9
        );
        // `-h` from the environment: `DU_BLOCK_SIZE=human-readable`
        assert!(
            pe(&[], &[("DU_BLOCK_SIZE", "human-readable")])
                .fmt
                .human
                .autoscale
        );
    }

    #[test]
    fn the_option_phase_is_replayed_in_command_line_order() {
        // `-X` files are read between the options, and the `-d`/`-t` errors sit where the
        // option did (`du.c:755-912`); `EndLoop` is where `if (!ok) usage ()` is.
        let s = p(&["-X", "a", "--exclude=b", "-X", "c", "d"]).steps;
        assert_eq!(
            s,
            [
                Step::ReadExclude("a".into()),
                Step::AddPattern(b"b".to_vec()),
                Step::ReadExclude("c".into()),
                Step::EndLoop
            ]
        );
        // xstrtol_fatal answers with no `Try` line (`du.c:841`, xstrtol-error.c:75)
        let s = p(&["-t", "x", "d", "-a"]).steps;
        assert_eq!(
            s,
            [Step::Die("invalid -t argument 'x'".into()), Step::EndLoop]
        );
        // an excluded operand is still an operand
        assert_eq!(
            p(&["--exclude=e", "d"]).operands,
            ["d"].map(OsString::from).to_vec()
        );
    }

    #[test]
    fn files0_from_and_operands_are_exclusive() {
        let m = msgs(&["d", "--files0-from=list"]);
        assert_eq!(
            m,
            [
                "extra operand ‘d’\nfile operands cannot be combined with --files0-from"
                    .to_string()
            ]
        );
        // `-` is the stage input: no file to open, and no `Step` for it
        let s = p(&["--files0-from=-"]).steps;
        assert_eq!(s, [Step::EndLoop]);
        // twice is twice: GNU reads both lists (`du.c:881` keeps the last, and the
        // upstream test `test_du_repeated_files0_from` shows the run succeeds)
        assert_eq!(
            p(&["--files0-from", "a", "--files0-from", "b"])
                .files0_from
                .as_deref(),
            Some(OsStr::new("b"))
        );
    }

    /// The pinned zone files: the `TZDIR` of every test run and of the reference container
    /// (`xtask/src/exec.rs:127-137`).
    const TZDIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../vendor/tzdata/2026f");
    /// One instant in July 2025 and one in January 2026, to pin the offset IN EFFECT rather
    /// than one fixed offset: DST is what separates them in the zones below.
    const JUL: i64 = 1_752_600_000;
    const JAN: i64 = 1_767_300_000;

    /// The time formats read `TZ` as glibc does (`du.c:899`, `localtz`; the core's
    /// `ParseCtx::tz`, api-0.92): a zone file under `TZDIR`, a POSIX `TZ` string with DST
    /// rules, `/etc/localtime` when `TZ` is unset, and glibc's fallbacks. Every expected
    /// offset and abbreviation is GNU's — `TZDIR=vendor/tzdata/2026f TZ=Z date -d @T
    /// '+%F %T %z %Z'` in the reference container (GNU 9.4, glibc 2.39) — never written by
    /// hand.
    #[test]
    fn the_time_zone_comes_from_the_environment() {
        // a test ParseCtx names no zone: UTC (`ParseCtx::localtime` is `None`)
        assert_eq!(p(&[]).tz.offset_at(JUL), 0);
        assert_eq!(pe(&[], &[("TZ", "UTC")]).tz.abbreviation(), "UTC");
        // POSIX spells the offset inverted: `UTC5` is UTC-5
        assert_eq!(pe(&[], &[("TZ", "UTC5")]).tz.offset_secs(), -5 * 3600);
        assert_eq!(
            pe(&[], &[("TZ", "UTC-5:30")]).tz.offset_secs(),
            5 * 3600 + 1800
        );
        // a POSIX string with DST rules needs no zone file
        let est = pe(&[], &[("TZ", "EST5EDT,M3.2.0,M11.1.0")]).tz;
        assert_eq!(est.at(JUL).offset_secs(), -4 * 3600);
        assert_eq!(est.at(JUL).abbreviation(), "EDT");
        assert_eq!(est.at(JAN).offset_secs(), -5 * 3600);
        assert_eq!(est.at(JAN).abbreviation(), "EST");
        // a zone NAME is a zone file: `Europe/Berlin` is +0200 in July and +0100 in
        // January. 0.1.2 read `TZ` through `Tz::parse` (the fixed-offset subset) and showed
        // UTC here — the bug 0.1.3 fixes.
        let berlin = pe(&[], &[("TZ", "Europe/Berlin"), ("TZDIR", TZDIR)]).tz;
        assert_eq!(berlin.at(JUL).offset_secs(), 2 * 3600);
        assert_eq!(berlin.at(JUL).abbreviation(), "CEST");
        assert_eq!(berlin.at(JAN).offset_secs(), 3600);
        assert_eq!(berlin.at(JAN).abbreviation(), "CET");
        // an offset that is not a whole number of hours
        let kolkata = pe(&[], &[("TZ", "Asia/Kolkata"), ("TZDIR", TZDIR)]).tz;
        assert_eq!(kolkata.at(JUL).offset_secs(), 5 * 3600 + 1800);
        assert_eq!(kolkata.at(JUL).abbreviation(), "IST");
        // a name with no zone file is glibc's fallback: UTC, named after its first part
        let nowhere = pe(&[], &[("TZ", "Asia/Nowhere"), ("TZDIR", TZDIR)]).tz;
        assert_eq!(nowhere.at(JUL).offset_secs(), 0);
        assert_eq!(nowhere.at(JUL).abbreviation(), "Asia");
        // `TZ` unset: the zone file `/etc/localtime` names, which the dispatcher sets
        let mut ctx = ctx_for(&[]);
        ctx.localtime = Some(PathBuf::from(format!("{TZDIR}/America/New_York")));
        let ny = parse(&matches_for(&[]), &ctx).expect("parse").tz;
        assert_eq!(ny.at(JUL).offset_secs(), -4 * 3600);
        assert_eq!(ny.at(JUL).abbreviation(), "EDT");
        assert_eq!(ny.at(JAN).offset_secs(), -5 * 3600);
        assert_eq!(ny.at(JAN).abbreviation(), "EST");
    }

    /// The core, not clap, answers `--help`/`--version`: they are declared as plain options
    /// so that `parse()` can order them after its own errors (08 §1.1, `applets/comm`).
    #[test]
    fn help_and_version_are_clap_display_actions() {
        for argv in [&["--help"][..], &["--version"]] {
            let e = command()
                .try_get_matches_from(["du"].iter().chain(argv))
                .unwrap_err();
            assert!(
                e.kind() == clap::error::ErrorKind::DisplayHelp
                    || e.kind() == clap::error::ErrorKind::DisplayVersion,
                "{argv:?}: {:?}",
                e.kind()
            );
        }
    }

    /// An option we do not have is refused by the core's getopt front end, not guessed.
    #[test]
    fn gnu_has_no_a_or_v_for_du() {
        // measured: `du -A` and `du -v` are `invalid option` in GNU 9.4, so `command()`
        // must not declare them (upstream's `options::VERBOSE` is left out for this reason)
        for c in ['A', 'v'] {
            assert!(
                command()
                    .try_get_matches_from(["du", &format!("-{c}")])
                    .is_err(),
                "-{c} must not be accepted"
            );
        }
    }

    /// `-t`'s signed rule: a negative threshold prints the small entries, and anything that
    /// parses to a negative zero is refused by `du.c:845-849` itself, not by the number
    /// parser, with that check's one fixed message (848).
    #[test]
    fn threshold_signs() {
        assert_eq!(p(&["-t", "0"]).threshold, Some(0));
        assert_eq!(p(&["-t", "-1"]).threshold, Some(-1));
        assert_eq!(p(&["--threshold=-1K"]).threshold, Some(-1024));
        const NEG0: &str = "invalid --threshold argument '-0'";
        // the value's own text never appears: only '-0', for every spelling
        for v in ["-0", "-0K", "-00", "-0x0"] {
            assert_eq!(msgs(&["-t", v]), [NEG0], "-t {v}");
        }
        for argv in [&["--threshold=-0"][..], &["--threshold", "-0"][..]] {
            assert_eq!(msgs(argv), [NEG0], "{argv:?}");
        }
        assert_eq!(msgs(&["-t", "--1"]), ["invalid -t argument '--1'"]);
        // a value that starts with a dash is still the option's (`allow_hyphen_values`)
        assert_eq!(p(&["-t", "-10"]).threshold, Some(-10));
    }

    // --- api-0.80: `OPTIONS_IN_ORDER` (04 §2, "Value errors before a later getopt
    // error") and api-0.81: `GETOPT_CONTINUES` (04 §2, "Errors GNU prints and reads
    // on" / "Option loops that go on after getopt errors"). NOTES.md, "In-loop and
    // post-loop checks" and "Deferred and fatal checks on a cut", is the full list.

    /// What the core does for an applet with `OPTIONS_IN_ORDER` (`registry.rs:341-360`):
    /// `OptTable::check_at` runs first; when it fails at argument *k*, `parse()` is
    /// called on the arguments before *k* with `options_cut = true`, and an error it
    /// returns there is printed instead of getopt's message. An `Ok` means the core
    /// prints its own error. With `GETOPT_CONTINUES` (`registry.rs:284-330`) the same
    /// happens once per getopt error, on a longer and longer prefix, and then on what
    /// the loop read after the last one; `lib.rs`'s test runs that whole path.
    fn core_parse(argv: &[&str]) -> Result<DuArgs, UsageError> {
        use gvnix_applet_api::getopt::OptTable;
        let cmd = command();
        let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
        let (args, cut): (Vec<OsString>, bool) = match OptTable::new(&cmd).check_at(&raw) {
            Ok(_) => (raw, false),
            Err((at, _)) => (raw[..at].to_vec(), true),
        };
        let m = cmd
            .try_get_matches_from(std::iter::once(OsString::from("du")).chain(args.iter().cloned()))
            .expect("clap takes the arguments before the option getopt failed on");
        let ctx = ParseCtx {
            prog: "du".into(),
            args,
            options_cut: cut,
            ..Default::default()
        };
        parse(&m, &ctx)
    }

    /// Every message of a `UsageError` in the order GNU's loop printed them: `earlier`
    /// first, then the error itself (`crates/gvnix-applet-api/src/errors.rs:66`).
    fn all_msgs(e: &UsageError) -> Vec<String> {
        e.messages().map(str::to_string).collect()
    }

    /// One `options_cut` parse of a prefix, and what it prints: `true` when the answer
    /// ENDS the run (its last error is not `deferred`), as the core's own `take` does
    /// (`registry.rs:296-302`). The messages are counted against `seen`: the same chain
    /// over a longer prefix repeats what a shorter one already printed.
    fn ask_cut(
        cmd: &clap::Command,
        prefix: &[OsString],
        out: &mut Vec<String>,
        seen: &mut usize,
    ) -> bool {
        let m = cmd
            .clone()
            .try_get_matches_from(prefix.iter().cloned())
            .ok();
        let Some(m) = m else {
            return false; // clap refuses the prefix: the core has no applet error there
        };
        let ctx = ParseCtx {
            prog: "du".into(),
            args: prefix.get(1..).unwrap_or(&[]).to_vec(),
            options_cut: true,
            ..Default::default()
        };
        match parse(&m, &ctx) {
            Ok(_) => false,
            Err(e) => {
                let all = all_msgs(&e);
                out.extend(all.iter().skip(*seen).cloned());
                *seen = (*seen).max(all.len());
                !e.deferred
            }
        }
    }

    /// What the core does for an applet with BOTH flags, `OPTIONS_IN_ORDER` and
    /// `GETOPT_CONTINUES` (`crates/gvnix-applet-api/src/registry.rs:284-330`): `OptTable::check_all`
    /// finds every getopt error and what the loop read before it, `parse()` is called on
    /// each of those prefixes AND on what the loop read after the last one, and the
    /// messages are COUNTED, so only what a longer answer adds is printed; an answer that
    /// is not `deferred` ends the run where it sits. Returns every line of such a run,
    /// the applet's and the core's, in the order the user sees them (no `<prog>: `).
    fn core_chain(argv: &[&str]) -> Vec<String> {
        use gvnix_applet_api::getopt::OptTable;
        let cmd = command();
        let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
        let checked = OptTable::new(&cmd).check_all(&raw);
        let with_prog = |v: &[OsString]| {
            let mut p: Vec<OsString> = Vec::new();
            p.push(OsString::from("du"));
            p.extend(v.iter().cloned());
            p
        };
        let mut out: Vec<String> = Vec::new();
        let mut seen = 0usize;
        for f in &checked.faults {
            let before = with_prog(&f.before);
            if ask_cut(&cmd, &before, &mut out, &mut seen) {
                return out; // the reference left its loop here: nothing after it is read
            }
            out.push(f.message.clone());
        }
        let rest = with_prog(&checked.clean);
        // what the loop read after the last error, up to a `--help`/`--version`
        let upto = usize::from(checked.ends);
        ask_cut(&cmd, &rest[..rest.len() - upto], &mut out, &mut seen);
        out
    }

    #[test]
    fn an_in_loop_value_error_is_reported_before_a_later_getopt_error() {
        // The values `du.c` refuses inside its option loop (the switch at du.c:759-923
        // of `while (true) { getopt_long … }`, du.c:754-924):
        //   * `-t`, `-B`: `xstrtol_fatal` (du.c:843-844, du.c:861-862 through
        //     xstrtol-error.c:75) and `-t -0`'s `error (EXIT_FAILURE, …)` (du.c:845-849)
        //     end the run inside the loop: one line, exit 1, no `Try` line;
        //   * `--time=WORD`: `XARGMATCH` (du.c:907-908) ends through
        //     `usage (EXIT_FAILURE)`: the message, the `Try` line, exit 1;
        //   * `-d`: `error (0, …); ok = false` (du.c:818-820) — the reference prints
        //     its line and KEEPS READING; `if (!ok) usage (EXIT_FAILURE)` after the
        //     loop (du.c:926-927) closes the run, so the `Try` line is the core's,
        //     printed after the last error of the loop (api-0.81: such a check comes
        //     back as `UsageError::deferred`, goldens `du-order-depth-*`).
        // `-t`'s `-0` refusal (du.c:845-849) ends the loop like `xstrtol_fatal` does, and
        // its message is that literal string for every spelling and every tail
        const NEG0: &str = "invalid --threshold argument '-0'";
        let time_msg = argmatch_msg("--time", "bogus", false, TIME_ARGS);
        const TIME_MSG: &str = "invalid argument ‘bogus’ for ‘--time’\nValid arguments are:\n  - ‘atime’, ‘access’, ‘use’\n  - ‘ctime’, ‘status’";
        assert_eq!(time_msg, TIME_MSG, "the reference argmatch block");
        // (arguments, every line the loop prints for them, in order, does the chain
        // end there, and does that line carry the `Try`?)
        // A chain that does NOT end it is deferred (`du.c:818-820`'s `ok = false`): the
        // core prints its own getopt error after it and closes the run with one `Try`
        // for the whole loop (`du.c:926-927`), so `hint` is the core's question there,
        // not ours; the exit code is still `USAGE_EXIT` (1), what every path above
        // exits with.
        for (argv, want, ends, with_try) in [
            (
                vec!["-t", "x", "-B"],
                vec!["invalid -t argument 'x'"],
                true,
                false,
            ),
            (
                vec!["-t", "x", "-Q"],
                vec!["invalid -t argument 'x'"],
                true,
                false,
            ),
            (
                vec!["-t", "x", "--bogus"],
                vec!["invalid -t argument 'x'"],
                true,
                false,
            ),
            (
                vec!["d", "-t", "x", "-Q"],
                vec!["invalid -t argument 'x'"],
                true,
                false,
            ),
            (
                vec!["-B", "x", "-B"],
                vec!["invalid -B argument 'x'"],
                true,
                false,
            ),
            (
                vec!["--block-size=x", "--bogus"],
                vec!["invalid --block-size argument 'x'"],
                true,
                false,
            ),
            (vec!["-t", "-0", "-Q"], vec![NEG0], true, false),
            (vec!["-t", "-0K", "-Q"], vec![NEG0], true, false),
            (vec!["-t", "-00", "--bogus"], vec![NEG0], true, false),
            (vec!["-t", "-0x0", "-B"], vec![NEG0], true, false),
            (vec!["--threshold=-0", "-Q"], vec![NEG0], true, false),
            (vec!["--threshold", "-0", "-Q"], vec![NEG0], true, false),
            (vec!["--time=bogus", "-Q"], vec![TIME_MSG], true, true),
            (
                vec!["-d", "x", "-B"],
                vec!["invalid maximum depth ‘x’"],
                false,
                false,
            ),
            (
                vec!["-d", "x", "-Q"],
                vec!["invalid maximum depth ‘x’"],
                false,
                false,
            ),
            (
                vec!["-d", "x", "--bogus"],
                vec!["invalid maximum depth ‘x’"],
                false,
                false,
            ),
        ] {
            let e = core_parse(&argv).unwrap_err();
            assert_eq!(
                all_msgs(&e),
                want,
                "{argv:?}: the whole chain, in loop order"
            );
            assert_eq!(
                e.code.unwrap_or(1),
                1,
                "{argv:?}: every path above exits EXIT_FAILURE from the loop"
            );
            assert_eq!(
                !e.deferred, ends,
                "{argv:?}: a deferred line keeps the loop going"
            );
            if ends {
                assert_eq!(e.hint, with_try, "{argv:?}: the Try line follows `usage`");
            }
        }
    }

    /// api-0.81, the half of the contract that carries more than one message (04 §2,
    /// "Errors GNU prints and reads on"): on a cut the walk collects EVERY error the
    /// reference's loop printed for those arguments and returns them as one
    /// `UsageError::chain` — `du.c:921-922`'s `default: ok = false` means the loop is
    /// still reading when the core's getopt check fails. The whole chain is returned for
    /// every cut, which is what lets the core count the messages it has already printed
    /// over a longer prefix (`registry.rs:296-300`).
    #[test]
    fn a_cut_returns_the_whole_chain_of_deferred_errors() {
        // two `error (0, 0, …)` checks (du.c:818-820) before the getopt error: both
        // lines, in the order the met them, and the chain is deferred, so the core
        // adds its own error and the one `Try` line after it
        let e = core_parse(&["-d", "x", "--max-depth=y", "-Q"]).unwrap_err();
        assert_eq!(
            all_msgs(&e),
            vec!["invalid maximum depth ‘x’", "invalid maximum depth ‘y’",],
            "two deferred errors, in order"
        );
        assert!(
            e.deferred,
            "the loop goes on after the last of them (du.c:921-922)"
        );
        assert_eq!(
            e.earlier[0], "invalid maximum depth ‘x’",
            "the first line is earlier"
        );
        assert_eq!(
            e.message, "invalid maximum depth ‘y’",
            "the last is the error"
        );
        // the prefix property the core's counting needs: the answer for a longer
        // prefix starts with every message of the answer for a shorter one
        let short = core_parse(&["-d", "x", "-Q"]).unwrap_err();
        let longer = core_parse(&["-d", "x", "-d", "y", "-d", "z", "-Q"]).unwrap_err();
        assert_eq!(
            all_msgs(&longer)[..all_msgs(&short).len()],
            all_msgs(&short),
            "a longer prefix repeats the shorter chain first"
        );
        assert_eq!(
            all_msgs(&longer),
            vec![
                "invalid maximum depth ‘x’",
                "invalid maximum depth ‘y’",
                "invalid maximum depth ‘z’",
            ]
        );
    }

    /// A check the reference ends its loop at comes back as the LAST item of the chain,
    /// unmarked: `xstrtol_fatal` (du.c:843-844 → xstrtol-error.c:75) exits inside the
    /// loop, so nothing behind it — not even the core's getopt error — is reached, and
    /// there is no `Try` line (it is `error (EXIT_FAILURE, …)`, not the loop's close).
    #[test]
    fn a_fatal_check_after_a_deferred_one_ends_the_chain() {
        let e = core_parse(&["-d", "x", "-t", "y", "-Q"]).unwrap_err();
        assert_eq!(
            all_msgs(&e),
            vec!["invalid maximum depth ‘x’", "invalid -t argument 'y'",],
            "the deferred line first, then the fatal one"
        );
        assert!(!e.deferred, "xstrtol_fatal leaves the loop (du.c:843-844)");
        assert!(!e.hint, "no `Try` line: the run ends inside the loop");
        assert_eq!(e.code, Some(1), "EXIT_FAILURE");
        // the same fatal check as the first message of the chain keeps its shape
        let f = core_parse(&["-t", "y", "-Q"]).unwrap_err();
        assert_eq!(all_msgs(&f), vec!["invalid -t argument 'y'"]);
        assert!(!f.deferred && !f.hint, "{f:?}");
        // `XARGMATCH`'s close is `usage (EXIT_FAILURE)`: the chain ends, WITH the `Try`
        let g = core_parse(&["-d", "x", "--time=bogus", "-Q"]).unwrap_err();
        assert!(
            g.message
                .starts_with("invalid argument ‘bogus’ for ‘--time’"),
            "{g:?}"
        );
        assert_eq!(
            all_msgs(&g)[..1],
            vec!["invalid maximum depth ‘x’"],
            "the deferred line still comes first"
        );
        assert!(
            !g.deferred,
            "du.c:907-908 ends through usage (EXIT_FAILURE)"
        );
        assert!(g.hint, "its own `Try` line, inside the loop");
    }

    /// `xstrtol-error.c:66-77` names the option as getopt SAW it, at the occurrence its
    /// loop REACHES: a token that is an earlier option's VALUE is not an occurrence
    /// (`-d -t --threshold=x` refuses `-d`'s value `-t`, then must say `--threshold`,
    /// not `-t`), a cluster ends at its first value-taking character (`-tB` is `-t`
    /// with the value `B`), and an abbreviation resolves to the long name (glibc's `oi`).
    #[test]
    fn a_name_is_taken_from_the_occurrence_getopt_reached() {
        // `-d`'s value is the token `-t`: no `-t` occurrence, so the refusal that follows
        // names the long option the user typed.
        assert_eq!(
            msgs(&["-d", "-t", "-a", "-S", "--threshold=x"]),
            vec![
                "invalid maximum depth ‘-t’",
                "invalid --threshold argument 'x'",
            ],
            "the value of one option is not an occurrence of another"
        );
        assert_eq!(
            msgs(&["-d", "-B", "--block-size=x"]),
            vec![
                "invalid maximum depth ‘-B’",
                "invalid --block-size argument 'x'",
            ],
            "the same for `-B`"
        );
        // the same chain reached through the core's cut (a getopt error in the middle):
        // the trailing prefix is `du -d -t -a -S --threshold=x`, a LONGER one than the
        // first cut, so the whole chain is asked for again and only the new line may
        // be printed — which needs the second occurrence to be named correctly.
        assert_eq!(
            core_chain(&["-d", "-t", "-a", "-S", "-Q", "--threshold=x"]),
            vec![
                "invalid maximum depth ‘-t’",
                "invalid option -- 'Q'",
                "invalid --threshold argument 'x'",
            ],
            "after the core's getopt error, the next occurrence is still named right"
        );
        // an abbreviation resolves to the whole long name (glibc's `longopts` index)
        assert_eq!(
            msgs(&["--thresh=x"]),
            vec!["invalid --threshold argument 'x'"],
            "--thresh is --threshold"
        );
        // a cluster: the value-taking character ends it (`-dBx` is `-d` with `Bx`)
        assert_eq!(
            msgs(&["-dBx"]),
            vec!["invalid maximum depth ‘Bx’"],
            "-dBx is one option, not three"
        );
    }

    #[test]
    fn without_a_cut_the_same_value_errors_are_carried_to_run() {
        // Nothing is cut (no getopt error), so the shape is unchanged: the refusals
        // are `Step`s replayed by `run.rs`, `-d`'s followed by the `EndLoop` usage
        // line (du.c:926-927).
        assert_eq!(
            p(&["-t", "x"]).steps,
            [Step::Die("invalid -t argument 'x'".into()), Step::EndLoop]
        );
        assert_eq!(
            p(&["-B", "x"]).steps,
            [Step::Die("invalid -B argument 'x'".into()), Step::EndLoop]
        );
        assert_eq!(
            p(&["-d", "x", "d"]).steps,
            [Step::Say("invalid maximum depth ‘x’".into()), Step::EndLoop]
        );
        let s = p(&["--time=bogus", "d"]).steps;
        let want_time = argmatch_msg("--time", "bogus", false, TIME_ARGS);
        assert!(
            matches!(
                s.as_slice(),
                [Step::DieTry(m), Step::EndLoop] if *m == want_time
            ),
            "{s:?}"
        );
    }

    #[test]
    fn a_cut_returns_ok_for_what_gnu_checks_after_its_loop() {
        use gvnix_applet_api::getopt::OptTable;
        // Every check `du.c` makes after its loop is behind the core's getopt error,
        // so the cut parse answers `Ok` and carries none of it:
        // `if (!ok) usage` (du.c:926-927), `-a` with `-s` (929-933), `-s` with
        // `--max-depth` (935-945), the `--inodes` warning (951-957), the
        // `time style` argmatch (962-1000), and the operand comparisons after
        // `optind` (1013-1042).
        for argv in [
            vec!["-a", "-s", "-Q"],
            vec!["-s", "-d", "1", "-Q"],
            vec!["--apparent-size", "--inodes", "-Q"],
            vec!["--time", "--time-style=banana", "-Q"],
            vec!["d", "--files0-from=l", "-Q"],
        ] {
            let x = core_parse(&argv).expect("Ok: the core prints its getopt error");
            assert_eq!(x.steps, Vec::<Step>::new(), "{argv:?}");
        }
        // the same arguments without a cut keep their steps (the goldens
        // `du-err-summarize-all`, `du-err-sum-depth-conflict`, `du-err-time-style-*`)
        assert_eq!(
            msgs(&["-a", "-s"]),
            ["cannot both summarize and show all entries"]
        );
        assert_eq!(
            msgs(&["-s", "-d", "1", "d"]),
            ["warning: summarizing conflicts with --max-depth=1"]
        );
        assert!(
            msgs(&["--time", "--time-style=banana", "d"])
                .first()
                .cloned()
                .unwrap_or_default()
                .starts_with("invalid argument ‘banana’ for ‘time style’"),
            "the time-style argmatch is still reported without a cut"
        );
        // `-Q` first cuts to nothing: the applet reports no error for an empty cut,
        // and getopt's own message is what the core prints (golden
        // `du-order-getopt-wins-threshold`).
        for argv in [vec!["-Q", "-t", "x"], vec!["-Q", "-d", "x"]] {
            let x = core_parse(&argv).expect("the cut is empty, so Ok");
            assert_eq!(x.steps, Vec::<Step>::new(), "{argv:?}");
            let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
            let (_, msg) = OptTable::new(&command()).check_at(&raw).unwrap_err();
            assert_eq!(msg, "invalid option -- 'Q'", "{argv:?}");
        }
    }
}
