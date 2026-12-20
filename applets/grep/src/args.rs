//! `command()` + `parse()` — the option surface of spec card §2, in GNU's order.
//!
//! `command()` lists the options in `grep.c`'s `long_options` order (`grep.c:504-548`):
//! the core's usage check prints its ambiguity candidates in definition order (04 §2).
//!
//! `parse()` splits its checks the way `grep.c` does. The value checks inside the
//! `while ((opt = get_nondigit_option (…)) != -1) switch (opt)` loop — `grep.c:2505-2823`,
//! whose `default:` is `usage (EXIT_TROUBLE)` — are answered here and end the run
//! (`OPTIONS_IN_ORDER`, api-0.80). What the reference checks *after* its loop (`grep.c:2827-2990`:
//! `--help`/`--version`, the pattern source rules, pattern compilation) is answered after
//! the option walk, and the parts of it that need I/O (`-f FILE`, and the compilation of
//! its patterns) are carried to `run()` in [`GrepArgs.error`]. NOTES.md keeps the full
//! list with the GNU line numbers.

use gvnix_applet_api::gnu::Dialect;
use gvnix_applet_api::gnu::PosixOptions;
use gvnix_applet_api::gnu::PosixRegex;
use gvnix_applet_api::locale::Codeset;
use gvnix_applet_api::prelude::*;

/// GNU's `usage()` short form, which follows every usage error (`grep.c:1967-1976` prints
/// it, then the "Try" line, and exits `EXIT_TROUBLE`).
pub const USAGE: &str = "\
Usage: grep [OPTION]... PATTERNS [FILE]...
Try 'grep --help' for more information.
";

/// `--help` (grep.c:1967-2231 `usage (EXIT_SUCCESS)`): the option table of `command()`,
/// which is `grep.c`'s `long_options` in order with its help strings.
pub fn help_text() -> String {
    let mut t = command().render_help().to_string();
    if !t.ends_with('\n') {
        t.push('\n');
    }
    t
}

/// `--version` (grep.c:2827-2836 `version_etc`): the gvnix form the other applets use.
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Grep as gvnix_applet_api::AppletImpl>::META)
}

/// `-E`/`-F`/`-G`: which syntax the patterns use (`-P` is out of scope, card §3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Matcher {
    Basic,
    Extended,
    Fixed,
}

/// `-l`/`-L`: which file names the run prints. `-q` overrides both (grep.c:2897-2901).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListMode {
    No,
    Matching,
    NonMatching,
}

/// `-H`/`-h`: the file-name prefix; `Unset` follows pitfall 2's rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrefixMode {
    Unset,
    Show,
    Hide,
}

/// `-a`, `-I`, `--binary-files`: what to do with a file that looks binary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinMode {
    Auto,
    Text,
    WithoutMatch,
}

/// A pattern source, in the order the options gave it. grep.c appends every `-e` value
/// and every `-f` file's contents to one buffer in option order; the operand is a pattern
/// only when no `-e`/`-f` appeared (grep.c:2842-2869).
#[derive(Clone, Debug)]
pub enum PatSrc {
    /// `-e PATTERNS` or the operand: bytes, split at newlines into patterns.
    Inline(Vec<u8>),
    /// `-f FILE`: read by `run()` (`-` is the stage input).
    File(OsString),
}

#[derive(Clone, Debug)]
pub struct GrepArgs {
    pub matcher: Matcher,
    pub pats: Vec<PatSrc>,
    pub operands: Vec<OsString>,
    /// A pattern error the reference reports after its option loop (grep.c:2985-2990):
    /// `run()` prints it before reading anything.
    pub error: Option<String>,
    /// The inline patterns, compiled here for `describe()`'s lowering (spec card §4.2)
    /// and reused by `run()`. Empty for `-F`.
    pub rx: Vec<PosixRegex>,
    pub display: Option<Display>,
    pub ignore_case: bool,
    pub invert: bool,
    pub word: bool,
    pub line_match: bool,
    pub count: bool,
    pub list: ListMode,
    /// `-m NUM`: `None` is unlimited (a negative value behaves that way, measured),
    /// `Some(0)` is the reference's "fail without reading the input" shortcut.
    pub max_count: Option<i64>,
    pub only_matching: bool,
    pub quiet: bool,
    pub suppress_errors: bool,
    pub line_number: bool,
    pub byte_offset: bool,
    pub prefix: PrefixMode,
    pub label: Option<OsString>,
    /// `-A`/`-B`/`-C`: `None` is the reference's `-1` ("unset"). `-C` sets the default an
    /// unset `-A`/`-B` falls back to (grep.c:2904-2907); an explicit `-A`/`-B` wins.
    pub ctx_before: Option<u64>,
    pub ctx_after: Option<u64>,
    pub ctx_default: Option<u64>,
    pub recursive: bool,
    pub deref_recursive: bool,
    /// `--include`/`--exclude` in option order, as one `(pattern, kind)` list: gnulib
    /// keeps them in ONE segment list (`exclude.c:493-505`), and a name that matches no
    /// segment takes the kind of the first option given (`exclude.c:495-505`). Keeping the
    /// two options in separate lists loses that order: measured, GNU's
    /// `grep -r --exclude=zzz --include=zzz PAT t` lists the names matching neither,
    /// while `--include=zzz --exclude=zzz` lists none.
    pub file_patterns: Vec<(Vec<u8>, crate::exclude::Kind)>,
    pub exclude_dir: Vec<Vec<u8>>,
    pub binary: BinMode,
    pub null_data: bool,
    pub null_names: bool,
    /// `--group-separator=SEP` / `--no-group-separator`: `sep_off` is the only case with
    /// no separator line at all; an empty SEP still prints the newline after it
    /// (grep.c:1390-1396: `fputs (group_separator); putchar ('\n')`).
    pub sep_off: bool,
    /// Whether `--group-separator` was given at all: its value may legitimately be
    /// empty, which still prints the newline after it (grep.c:1390-1396).
    pub sep_custom: bool,
    pub sep_text: Vec<u8>,
    pub line_buffered: bool,
    /// The run's locale: `PosixOptions.utf8`, and grep.c:1163-1170's rule that a line
    /// whose bytes are not a valid encoding is not printed.
    pub utf8: bool,
}

/// `--help`/`--version`: grep sets a flag in its loop and acts on it after the loop
/// (grep.c:2839-2840), so an in-loop value error still wins and no help is printed.
/// Declared as plain flags (not clap's help/version actions: api-0.4 lets those end
/// option processing, which is what *most* tools do and `grep.c` does not) and printed
/// by `run()`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// Option ids, in `grep.c`'s `long_options` order.
mod ids {
    pub const BASIC: &str = "basic-regexp";
    pub const EXTENDED: &str = "extended-regexp";
    pub const FIXED: &str = "fixed-strings";
    pub const PERL: &str = "perl-regexp";
    pub const AFTER: &str = "after-context";
    pub const BEFORE: &str = "before-context";
    pub const BINARY_FILES: &str = "binary-files";
    pub const BYTE_OFFSET: &str = "byte-offset";
    /// `-I`: short-only, like `grep.c:504-548` (no long option names it).
    pub const WITHOUT_MATCH: &str = "binary-files-without-match";
    pub const CONTEXT: &str = "context";
    /// `-0`…`-9`: the digits of a `-NUM`, which the reference reads as `--context=NUM`
    /// (`get_nondigit_option`, grep.c:2121-2171). Declared one per digit because the core's
    /// walk resolves a cluster character by character; joined back into a name by
    /// [`digit_run`], and refused (NOTES.md known differences, REVIEW.md finding 11).
    pub const CTX_DIGITS: [&str; 10] = [
        "context-digit-0",
        "context-digit-1",
        "context-digit-2",
        "context-digit-3",
        "context-digit-4",
        "context-digit-5",
        "context-digit-6",
        "context-digit-7",
        "context-digit-8",
        "context-digit-9",
    ];
    pub const COLOR: &str = "color";
    pub const COUNT: &str = "count";
    pub const DEVICES: &str = "devices";
    pub const DIRECTORIES: &str = "directories";
    pub const EXCLUDE: &str = "exclude";
    pub const EXCLUDE_FROM: &str = "exclude-from";
    pub const EXCLUDE_DIR: &str = "exclude-dir";
    pub const FILE: &str = "file";
    pub const FILES_WITH: &str = "files-with-matches";
    pub const FILES_WITHOUT: &str = "files-without-match";
    pub const GROUP_SEP: &str = "group-separator";
    pub const INCLUDE: &str = "include";
    pub const IGNORE_CASE: &str = "ignore-case";
    /// `-y`: short-only, an alias of `-i` (what `grep.c`'s usage line means by
    /// "-i, -y"). Declared as an option of its own because the core's walk reads the
    /// option table, not clap's aliases (REVIEW.md finding 11).
    pub const IGNORE_CASE_Y: &str = "ignore-case-y";
    pub const NO_IGNORE_CASE: &str = "no-ignore-case";
    pub const INITIAL_TAB: &str = "initial-tab";
    pub const LABEL: &str = "label";
    pub const LINE_BUFFERED: &str = "line-buffered";
    pub const LINE_NUMBER: &str = "line-number";
    pub const LINE_REGEXP: &str = "line-regexp";
    pub const MAX_COUNT: &str = "max-count";
    pub const NO_FILENAME: &str = "no-filename";
    pub const NO_GROUP_SEP: &str = "no-group-separator";
    pub const NO_MESSAGES: &str = "no-messages";
    pub const NULL: &str = "null";
    pub const NULL_DATA: &str = "null-data";
    pub const ONLY_MATCHING: &str = "only-matching";
    pub const QUIET: &str = "quiet";
    pub const RECURSIVE: &str = "recursive";
    pub const DEREF_RECURSIVE: &str = "dereference-recursive";
    pub const REGEXP: &str = "regexp";
    pub const INVERT: &str = "invert-match";
    pub const TEXT: &str = "text";
    pub const BINARY: &str = "binary";
    pub const UNIX_BYTE_OFFSETS: &str = "unix-byte-offsets";
    pub const VERSION: &str = "version";
    pub const WITH_FILENAME: &str = "with-filename";
    pub const WORD_REGEXP: &str = "word-regexp";
    pub const HELP: &str = "help";
    pub const POSITIONS: &str = "positions";
}

// --------------------------------------------------------------------------- command

/// A flag, with GNU's short and long names.
fn flag(id: &'static str, short: char, long: &'static str, help: &'static str) -> Arg {
    Arg::new(id)
        .short(short)
        .long(long)
        .action(ArgAction::SetTrue)
        .help(help)
}

fn flag_l(id: &'static str, long: &'static str, help: &'static str) -> Arg {
    Arg::new(id)
        .long(long)
        .action(ArgAction::SetTrue)
        .help(help)
}

/// An option that takes a value. glibc takes a value that begins with `-`
/// (`-f -`, `-A -1`, `-e -x`), so every one of these allows hyphen values.
fn val(
    id: &'static str,
    short: char,
    long: &'static str,
    help: &'static str,
    name: &'static str,
    append: ArgAction,
) -> Arg {
    Arg::new(id)
        .short(short)
        .long(long)
        .value_name(name)
        .help(help)
        .action(append)
        .allow_hyphen_values(true)
        .value_parser(value_parser!(OsString))
}

fn val_l(
    id: &'static str,
    long: &'static str,
    help: &'static str,
    name: &'static str,
    append: ArgAction,
) -> Arg {
    Arg::new(id)
        .long(long)
        .value_name(name)
        .help(help)
        .action(append)
        .allow_hyphen_values(true)
        .value_parser(value_parser!(OsString))
}

pub fn command() -> clap::Command {
    use ids::*;
    // `grep.c:504-548` is the order; aliases follow `grep.c`'s own table
    // (`fixed-regexp`/`fixed-strings`, `colour`, `silent`).
    clap::Command::new("grep")
        .about("Search for PATTERNS in each FILE.")
        .override_usage("grep [OPTION]... PATTERNS [FILE]...")
        .help_template("{usage-heading} {usage}\n\n{about-with-newline}\n{options}\n{after-help}")
        .disable_help_flag(true)
        .disable_version_flag(true)
        // GNU re-reads an option: booleans are idempotent, valued options take the last.
        .args_override_self(true)
        .infer_long_args(true)
        .arg(flag(
                BASIC,
                'G',
                BASIC, "PATTERNS are basic regular expressions"))
        .arg(flag(
                EXTENDED,
                'E',
                EXTENDED, "PATTERNS are extended regular expressions"))
        .arg(
            flag(
                FIXED,
                'F',
                FIXED, "PATTERNS are strings")
                .alias("fixed-regexp")
                .visible_alias("fixed-strings"),
        )
        .arg(flag(
                PERL,
                'P',
                PERL, "PATTERNS are Perl regular expressions"))
        // `-A`, `-B`, `-C` and `-m` collect every occurrence: `grep.c` checks each value
        // where it stands in its option loop (1017-1018, 1045-1046, 1111-1112, 1147-1148),
        // so `grep -C x -C y` reports `x`, not `y` (REVIEW.md finding 4). The last value
        // still wins, as each `case` assigns to the same variable.
        .arg(val(
                AFTER,
                'A',
                AFTER, "print NUM lines of trailing context", "NUM", ArgAction::Append))
        .arg(val(
                BEFORE,
                'B',
                BEFORE, "print NUM lines of leading context", "NUM", ArgAction::Append))
        .arg(
            val_l(
                BINARY_FILES,
                BINARY_FILES,
                "assume that binary files are TYPE; TYPE is 'binary', 'text', or 'without-match'",
                "TYPE",
                ArgAction::Set,
            ),
        )
        .arg(flag(
                BYTE_OFFSET,
                'b',
                BYTE_OFFSET, "print the byte offset with output lines"))
        .arg(
            Arg::new(WITHOUT_MATCH)
                .short('I')
                .action(ArgAction::SetTrue)
                .help("equivalent to --binary-files=without-match"),
        )
        .arg(Arg::new(CTX_DIGITS[0]).short('0').action(ArgAction::SetTrue).hide(true))
        .arg(Arg::new(CTX_DIGITS[1]).short('1').action(ArgAction::SetTrue).hide(true))
        .arg(Arg::new(CTX_DIGITS[2]).short('2').action(ArgAction::SetTrue).hide(true))
        .arg(Arg::new(CTX_DIGITS[3]).short('3').action(ArgAction::SetTrue).hide(true))
        .arg(Arg::new(CTX_DIGITS[4]).short('4').action(ArgAction::SetTrue).hide(true))
        .arg(Arg::new(CTX_DIGITS[5]).short('5').action(ArgAction::SetTrue).hide(true))
        .arg(Arg::new(CTX_DIGITS[6]).short('6').action(ArgAction::SetTrue).hide(true))
        .arg(Arg::new(CTX_DIGITS[7]).short('7').action(ArgAction::SetTrue).hide(true))
        .arg(Arg::new(CTX_DIGITS[8]).short('8').action(ArgAction::SetTrue).hide(true))
        .arg(Arg::new(CTX_DIGITS[9]).short('9').action(ArgAction::SetTrue).hide(true))
        .arg(val(
                CONTEXT,
                'C',
                CONTEXT,
                "print NUM lines of output context (-NUM does the same)",
                "NUM",
                ArgAction::Append,
            ))

        .arg(
            Arg::new(COLOR)
                .long(COLOR)
                .alias("colour")
                .visible_alias("color")
                .value_name("WHEN")
                .help("use markers to highlight the matching strings; WHEN is 'always', 'never', or 'auto'")
                .action(ArgAction::Set)
                .num_args(0..=1)
                .require_equals(true)
                // a bare `--color` means `--color=auto` (grep.c:2766: `color_option = 2`)
                .default_missing_value("auto")
                .value_parser(value_parser!(OsString)),
        )
        .arg(flag(
                COUNT,
                'c',
                COUNT, "print only a count of selected lines per FILE"))
        .arg(
            val(
                DEVICES,
                'D',
                DEVICES, "how to handle devices, FIFOs and sockets; ACTION is 'read' or 'skip'",
                "ACTION",
                ArgAction::Set,
            ),
        )
        .arg(
            val(
                DIRECTORIES,
                'd',
                DIRECTORIES, "how to handle directories; ACTION is 'read', 'recurse', or 'skip'",
                "ACTION",
                ArgAction::Set,
            ),
        )
        .arg(val_l(
                EXCLUDE,
                EXCLUDE, "skip files that match GLOB", "GLOB", ArgAction::Append))
        .arg(
            val_l(
                EXCLUDE_FROM,
                EXCLUDE_FROM,
                "skip files that match any file pattern from FILE",
                "FILE",
                ArgAction::Append,
            ),
        )
        .arg(
            val_l(
                EXCLUDE_DIR,
                EXCLUDE_DIR,
                "skip directories that match GLOB",
                "GLOB",
                ArgAction::Append,
            ),
        )
        .arg(val(
                FILE,
                'f',
                FILE, "take PATTERNS from FILE", "FILE", ArgAction::Append))
        .arg(
            flag(
                FILES_WITH,
                'l',
                FILES_WITH, "print only names of FILEs with selected lines",
            ),
        )
        .arg(
            flag(
                FILES_WITHOUT,
                'L',
                FILES_WITHOUT, "print only names of FILEs with no selected lines",
            ),
        )
        .arg(
            val_l(
                GROUP_SEP,
                GROUP_SEP,
                "print SEP on line between matches with context",
                "SEP",
                ArgAction::Set,
            ),
        )
        .arg(
            val_l(
                INCLUDE,
                INCLUDE,
                "search only files that match GLOB (a file pattern)",
                "GLOB",
                ArgAction::Append,
            ),
        )
        .arg(
            flag(
                IGNORE_CASE,
                'i',
                IGNORE_CASE, "ignore case distinctions in patterns and data"),
        )
        .arg(
            Arg::new(IGNORE_CASE_Y)
                .short('y')
                .action(ArgAction::SetTrue)
                .help("same as -i"),
        )
        .arg(flag_l(
                NO_IGNORE_CASE,
                NO_IGNORE_CASE, "do not ignore case distinctions (default)"))
        .arg(flag(
                INITIAL_TAB,
                'T',
                INITIAL_TAB, "make tabs line up (if needed)"))
        .arg(val_l(
                LABEL,
                LABEL, "use LABEL as the standard input file name prefix", "LABEL", ArgAction::Set))
        .arg(flag_l(
                LINE_BUFFERED,
                LINE_BUFFERED, "flush output on every line"))
        .arg(flag(
                LINE_NUMBER,
                'n',
                LINE_NUMBER, "print line number with output lines"))
        .arg(flag(
                LINE_REGEXP,
                'x',
                LINE_REGEXP, "match only whole lines"))
        .arg(
            val(
                MAX_COUNT,
                'm',
                MAX_COUNT, "stop after NUM selected lines",
                "NUM",
                ArgAction::Append,
            ),
        )
        .arg(flag(
                NO_FILENAME,
                'h',
                NO_FILENAME, "suppress the file name prefix on output"))
        .arg(flag_l(
                NO_GROUP_SEP,
                NO_GROUP_SEP, "do not print separator for matches with context"))
        .arg(flag(
                NO_MESSAGES,
                's',
                NO_MESSAGES, "suppress error messages"))
        .arg(flag(
                NULL,
                'Z',
                NULL, "print 0 byte after FILE name"))
        .arg(flag(
                NULL_DATA,
                'z',
                NULL_DATA, "a data line ends in 0 byte, not newline"))
        .arg(flag(
                ONLY_MATCHING,
                'o',
                ONLY_MATCHING, "show only nonempty parts of lines that match"))
        .arg(flag(
                QUIET,
                'q',
                QUIET, "suppress all normal output").alias("silent"))
        .arg(flag(
                RECURSIVE,
                'r',
                RECURSIVE, "like --directories=recurse"))
        .arg(
            flag(
                DEREF_RECURSIVE,
                'R',
                DEREF_RECURSIVE, "likewise, but follow all symlinks",
            ),
        )
        .arg(val(
                REGEXP,
                'e',
                REGEXP, "use PATTERNS for matching", "PATTERNS", ArgAction::Append))
        .arg(flag(
                INVERT,
                'v',
                INVERT, "select non-matching lines"))
        .arg(flag(
                TEXT,
                'a',
                TEXT, "equivalent to --binary-files=text"))
        .arg(flag(
                BINARY,
                'U',
                BINARY, "do not strip CR characters at EOL (MSDOS/Windows)"))
        .arg(flag(
                UNIX_BYTE_OFFSETS,
                'u',
                UNIX_BYTE_OFFSETS, "obsolete: it had no effect"))
        .arg(flag(
                VERSION,
                'V',
                VERSION, "display version information and exit"))
        .arg(flag(
                WITH_FILENAME,
                'H',
                WITH_FILENAME, "print file name with output lines"))
        .arg(flag(
                WORD_REGEXP,
                'w',
                WORD_REGEXP, "match only whole words"))
        .arg(flag_l(
                HELP,
                HELP, "display this help text and exit"))
        .arg(
            Arg::new(POSITIONS)
                .num_args(0..)
                .value_parser(value_parser!(OsString)),
        )
        .after_help(
            "When FILE is '-', read standard input.  With no FILE, read '.' if\n\
             recursive, '-' otherwise.  With fewer than two FILEs, assume -h.\n\
             Exit status is 0 if any line is selected, 1 otherwise;\n\
             if any error occurs and -q is not given, the exit status is 2.\n\
             PATTERNS can contain multiple patterns separated by newlines.\n",
        )
}

// --------------------------------------------------------------------- the option walk

/// Every option id, with whether it carries a value. `events` uses this to rebuild the
/// order the arguments came in, which is what decides which message the reference prints
/// first (the same table `du` walks, 04 §2's "Options are checked in order").
const ALL_IDS: &[(&str, bool)] = &[
    (ids::BASIC, false),
    (ids::EXTENDED, false),
    (ids::FIXED, false),
    (ids::PERL, false),
    (ids::AFTER, true),
    (ids::BEFORE, true),
    (ids::BINARY_FILES, true),
    (ids::BYTE_OFFSET, false),
    (ids::WITHOUT_MATCH, false),
    (ids::CONTEXT, true),
    (ids::CTX_DIGITS[0], false),
    (ids::CTX_DIGITS[1], false),
    (ids::CTX_DIGITS[2], false),
    (ids::CTX_DIGITS[3], false),
    (ids::CTX_DIGITS[4], false),
    (ids::CTX_DIGITS[5], false),
    (ids::CTX_DIGITS[6], false),
    (ids::CTX_DIGITS[7], false),
    (ids::CTX_DIGITS[8], false),
    (ids::CTX_DIGITS[9], false),
    (ids::COLOR, true),
    (ids::COUNT, false),
    (ids::DEVICES, true),
    (ids::DIRECTORIES, true),
    (ids::EXCLUDE, true),
    (ids::EXCLUDE_FROM, true),
    (ids::EXCLUDE_DIR, true),
    (ids::FILE, true),
    (ids::FILES_WITH, false),
    (ids::FILES_WITHOUT, false),
    (ids::GROUP_SEP, true),
    (ids::INCLUDE, true),
    (ids::IGNORE_CASE, false),
    (ids::IGNORE_CASE_Y, false),
    (ids::NO_IGNORE_CASE, false),
    (ids::INITIAL_TAB, false),
    (ids::LABEL, true),
    (ids::LINE_BUFFERED, false),
    (ids::LINE_NUMBER, false),
    (ids::LINE_REGEXP, false),
    (ids::MAX_COUNT, true),
    (ids::NO_FILENAME, false),
    (ids::NO_GROUP_SEP, false),
    (ids::NO_MESSAGES, false),
    (ids::NULL, false),
    (ids::NULL_DATA, false),
    (ids::ONLY_MATCHING, false),
    (ids::QUIET, false),
    (ids::RECURSIVE, false),
    (ids::DEREF_RECURSIVE, false),
    (ids::REGEXP, true),
    (ids::INVERT, false),
    (ids::TEXT, false),
    (ids::BINARY, false),
    (ids::UNIX_BYTE_OFFSETS, false),
    (ids::VERSION, false),
    (ids::WITH_FILENAME, false),
    (ids::WORD_REGEXP, false),
    (ids::HELP, false),
];

/// The options of this invocation in the order the user typed them.
fn events(m: &ArgMatches) -> Vec<(usize, &'static str, Option<OsString>)> {
    let mut ev: Vec<(usize, &'static str, Option<OsString>)> = Vec::new();
    for (id, valued) in ALL_IDS {
        if m.value_source(id) != Some(clap::parser::ValueSource::CommandLine) {
            continue;
        }
        let idx: Vec<usize> = m.indices_of(id).map(|v| v.collect()).unwrap_or_default();
        if !valued {
            for i in idx {
                ev.push((i, id, None));
            }
            continue;
        }
        let vals: Vec<OsString> = m
            .get_many::<OsString>(id)
            .map(|v| v.cloned().collect())
            .unwrap_or_default();
        for (i, v) in idx.iter().zip(vals) {
            ev.push((*i, id, Some(v)));
        }
    }
    ev.sort_by_key(|e| e.0);
    ev
}

/// How many digits of a `-NUM` the reference keeps before it writes `...` and refuses the
/// number (grep.c:2163-2167; measured: 22 digits are named as 21 of them plus `...`).
const MAX_NUM_DIGITS: usize = 21;

/// The short options whose value is the *next* argument (`-A -5`): digits there belong to
/// the value, not to a `-NUM`. Read from the command's own definitions, so it cannot drift.
fn short_valued() -> &'static [char] {
    static VALUED: std::sync::OnceLock<Vec<char>> = std::sync::OnceLock::new();
    VALUED.get_or_init(|| {
        command()
            .get_arguments()
            .filter(|arg| matches!(arg.get_action(), ArgAction::Set | ArgAction::Append))
            .filter_map(|arg| arg.get_short())
            .collect()
    }) as &[char]
}

/// The runs of digits that the reference's `-NUM` reads, in the order its option loop reads
/// them. `get_nondigit_option` (grep.c:2121-2171) collects the digits of one argument into
/// one number — a new argument starts a new number, which is why `-12` is 12 and `-1 -2` is
/// two contexts whose last, 2, stands — and keeps at most [`MAX_NUM_DIGITS`] of them, writing
/// `...` and letting `context_length_arg` refuse the rest (2163-2169; measured: 22 digits are
/// named as 21 of them plus `...`). Each entry is what to name and how many digits it really
/// is, which is how many option characters the walk hands over.
fn digit_runs(args: &[OsString]) -> Vec<(String, usize)> {
    let valued = short_valued();
    let mut out: Vec<(String, usize)> = Vec::new();
    let mut options = true;
    let mut taken_as_value = false;
    for a in args {
        if taken_as_value {
            taken_as_value = false;
            continue;
        }
        let b = a.as_encoded_bytes();
        if !options || b == b"-" {
            continue;
        }
        if b == b"--" {
            options = false;
            continue;
        }
        let Some(rest) = b.strip_prefix(b"-") else {
            continue;
        };
        if rest.starts_with(b"-") {
            // a long option: `--context=12` is one value, and a `--` name is never digits
            continue;
        }
        let mut run = String::new();
        let mut i = 0;
        while i < rest.len() {
            let c = rest[i];
            if c.is_ascii_digit() {
                run.push(c as char);
                i += 1;
                continue;
            }
            if !run.is_empty() {
                out.push((num_name(&run), run.len()));
            }
            let ch = c as char;
            if valued.contains(&ch) {
                // the rest of the cluster is its value; an empty rest takes the next argument
                taken_as_value = i + 1 == rest.len();
                break;
            }
            i += 1;
        }
        if !run.is_empty() {
            out.push((num_name(&run), run.len()));
        }
    }
    out
}

/// What a run of digits becomes as a context length: `get_nondigit_option` (grep.c:2140-2146)
/// drops the leading zeros instead of counting them, keeps at most [`MAX_NUM_DIGITS`] of the
/// rest, and writes `...` when there are more, which `context_length_arg` then refuses
/// (measured: 25 nines are named as 21 of them plus `...`, and 30 zeros then 5 nines are the
/// context 5). A run of only zeros is the context 0.
fn num_name(run: &str) -> String {
    let body = match run.trim_start_matches('0') {
        "" => "0",
        body => body,
    };
    if body.len() > MAX_NUM_DIGITS {
        format!("{}...", &body[..MAX_NUM_DIGITS])
    } else {
        body.to_string()
    }
}

/// The number a `-NUM` option stands for. The core's walk resolves a cluster one character at
/// a time, so a run of digits arrives as that many options; [`digit_runs`] pairs them back up.
struct NumRuns {
    runs: Vec<(String, usize)>,
    at: usize,
    used: usize,
}

impl NumRuns {
    fn of(args: &[OsString]) -> Self {
        Self {
            runs: digit_runs(args),
            at: 0,
            used: 0,
        }
    }

    /// The number of the next digit option.
    fn next(&mut self) -> &str {
        if self.used >= self.runs.get(self.at).map(|(_, n)| *n).unwrap_or(0) {
            self.at += 1;
            self.used = 0;
        }
        let Some((run, _)) = self.runs.get(self.at) else {
            return "";
        };
        self.used += 1;
        run
    }
}

/// The positional arguments, in order.
fn positions(m: &ArgMatches) -> Vec<OsString> {
    m.get_many::<OsString>(ids::POSITIONS)
        .map(|v| v.cloned().collect())
        .unwrap_or_default()
}

fn refused(flag: &str) -> UsageError {
    UsageError::unsupported(flag)
}

/// A `die (EXIT_TROUBLE, 0, …)` inside the option loop: the message and exit 2, no
/// "Try" line (measured: `grep -A x -Q` stops at the value).
fn died(message: &str) -> UsageError {
    UsageError::fatal(message, 2)
}

/// `xstrtoimax (str, 0, 10, out, "")` (gnulib `xstrtol`): leading `isspace`, an optional
/// sign, decimal digits, and nothing else; `LONGINT_OVERFLOW` is a value out of `intmax_t`
/// range, which `grep.c` accepts and ceils (`grep.c:239-246` for `-m`,
/// `context_length_arg` at 825-841).
fn imax(v: &[u8]) -> Option<i64> {
    let blank =
        |b: u8| b == b' ' || b == b'\t' || b == b'\n' || b == b'\x0b' || b == b'\x0c' || b == b'\r';
    let mut i = 0;
    while i < v.len() && blank(v[i]) {
        i += 1;
    }
    let neg = i < v.len() && v[i] == b'-';
    if i < v.len() && (v[i] == b'+' || v[i] == b'-') {
        i += 1;
    }
    let digits_at = i;
    let mut acc: u64 = 0;
    let mut over = false;
    while i < v.len() && v[i] >= b'0' && v[i] <= b'9' {
        let d = (v[i] - b'0') as u64;
        i += 1;
        if acc > (u64::MAX - d) / 10 {
            over = true;
        } else {
            acc = acc * 10 + d;
        }
    }
    // no digits, or anything left over: `LONGINT_INVALID` (the last argument of
    // `xstrtoimax` is "", so a suffix is not allowed).
    if i == digits_at || i != v.len() {
        return None;
    }
    // `LONGINT_OVERFLOW` clamps to the bound rather than refusing (`xstrtoimax`), so
    // `-C 9223372036854775808` is the largest context, not a bad value (measured).
    if over || acc > i64::MAX as u64 {
        return Some(if neg { i64::MIN } else { i64::MAX });
    }
    if neg && acc == (i64::MAX as u64) + 1 {
        return Some(i64::MIN);
    }
    Some(if neg { -(acc as i64) } else { acc as i64 })
}

/// A context length: `-A`/`-B`/`-C` refuse a negative value (`grep.c:832-839`,
/// `if (0 <= *out) break;`), and the message names the value as the bytes it was
/// (`"%s: %s"` → `x: invalid context length argument`).
fn context_len(v: &[u8]) -> Option<u64> {
    match imax(v) {
        Some(x) => {
            if x >= 0 {
                Some(x as u64)
            } else {
                None
            }
        }
        None => None,
    }
}

// --------------------------------------------------------------------------- parse

/// The starting point of one invocation, exactly as `main` initialises its flags
/// (`grep.c:2470-2500`): BRE, `-e`/`-f` unset, no context, `max_count = INTMAX_MAX`,
/// the group separator `--`, filename output undecided.
fn defaults(ctx: &ParseCtx) -> GrepArgs {
    GrepArgs {
        matcher: Matcher::Basic,
        pats: Vec::new(),
        operands: Vec::new(),
        error: None,
        rx: Vec::new(),
        display: None,
        ignore_case: false,
        invert: false,
        word: false,
        line_match: false,
        count: false,
        list: ListMode::No,
        max_count: None,
        only_matching: false,
        quiet: false,
        suppress_errors: false,
        line_number: false,
        byte_offset: false,
        prefix: PrefixMode::Unset,
        label: None,
        ctx_before: None,
        ctx_after: None,
        ctx_default: None,
        recursive: false,
        deref_recursive: false,
        file_patterns: Vec::new(),
        exclude_dir: Vec::new(),
        binary: BinMode::Auto,
        null_data: false,
        null_names: false,
        sep_off: false,
        sep_custom: false,
        sep_text: Vec::new(),
        line_buffered: false,
        utf8: Codeset::from_env(|k| ctx.env.get(OsStr::new(k)).cloned()).is_utf8(),
    }
}

/// The bytes of an option's value, or none.
fn raw_of(v: &Option<OsString>) -> &[u8] {
    match v {
        Some(o) => o.as_encoded_bytes(),
        None => b"",
    }
}

fn taken_of(v: &Option<OsString>) -> OsString {
    match v {
        Some(o) => o.clone(),
        None => OsString::new(),
    }
}

pub fn parse(m: &ArgMatches, ctx: &ParseCtx) -> Result<GrepArgs, UsageError> {
    let mut a = defaults(ctx);
    let mut num = NumRuns::of(&ctx.args);
    for (_, id, v) in events(m) {
        match id {
            id if ids::CTX_DIGITS.contains(&id) => {
                // `-NUM` is `--context=NUM`: `get_nondigit_option` (grep.c:2121-2171) joins
                // one argument's digits into a number and gives it to `context_length_arg`,
                // the same check `-A`, `-B` and `-C` values go through; 2905-2907 then uses it
                // as `default_context`, where an explicit `-A` or `-B` has not spoken. A later
                // `-NUM` replaces an earlier one, as the reference's assignment does (2525).
                let run = num.next();
                match context_len(run.as_bytes()) {
                    Some(n) => a.ctx_default = Some(n),
                    None => return Err(died(&context_error(run.as_bytes()))),
                }
            }
            ids::BASIC => a.matcher = Matcher::Basic,
            ids::EXTENDED => a.matcher = Matcher::Extended,
            ids::FIXED => a.matcher = Matcher::Fixed,
            ids::PERL => return Err(refused("-P")),
            ids::AFTER => {
                let raw = raw_of(&v);
                match context_len(raw) {
                    Some(n) => a.ctx_after = Some(n),
                    None => return Err(died(&context_error(raw))),
                }
            }
            ids::BEFORE => {
                let raw = raw_of(&v);
                match context_len(raw) {
                    Some(n) => a.ctx_before = Some(n),
                    None => return Err(died(&context_error(raw))),
                }
            }
            ids::CONTEXT => {
                let raw = raw_of(&v);
                match context_len(raw) {
                    Some(n) => a.ctx_default = Some(n),
                    None => return Err(died(&context_error(raw))),
                }
            }
            ids::BYTE_OFFSET => a.byte_offset = true,
            ids::WITHOUT_MATCH => a.binary = BinMode::WithoutMatch,
            ids::BINARY_FILES => {
                let raw = raw_of(&v);
                a.binary = match raw {
                    b"binary" => BinMode::Auto,
                    b"text" => BinMode::Text,
                    b"without-match" => BinMode::WithoutMatch,
                    _ => return Err(died("unknown binary-files type")),
                };
            }
            ids::COLOR => {
                // `grep.c:2749-2768`: the value decides `color_option`, and anything else
                // it does not recognise sets `show_help = 1` (measured: `--color=zz` prints
                // the full help and exits 0). Colouring itself is out of scope (card §3),
                // so `always/yes/force` is refused and the rest is accepted as no colour.
                match colour_of(raw_of(&v)) {
                    Colour::Off | Colour::Auto => {}
                    Colour::Always => return Err(refused("--color=always")),
                    Colour::Bad => a.display = Some(Display::Help),
                }
            }
            ids::COUNT => a.count = true,
            ids::DEVICES => return Err(refused("-D")),
            ids::DIRECTORIES => return Err(refused("-d")),
            ids::EXCLUDE => {
                a.file_patterns
                    .push((raw_of(&v).to_vec(), crate::exclude::Kind::Exclude));
            }
            ids::EXCLUDE_FROM => return Err(refused("--exclude-from")),
            ids::EXCLUDE_DIR => a.exclude_dir.push(raw_of(&v).to_vec()),
            ids::FILE => a.pats.push(PatSrc::File(taken_of(&v))),
            ids::FILES_WITH => a.list = ListMode::Matching,
            ids::FILES_WITHOUT => a.list = ListMode::NonMatching,
            ids::GROUP_SEP => {
                a.sep_text = raw_of(&v).to_vec();
                a.sep_custom = true;
                a.sep_off = false;
            }
            ids::INCLUDE => {
                a.file_patterns
                    .push((raw_of(&v).to_vec(), crate::exclude::Kind::Include));
            }
            ids::IGNORE_CASE | ids::IGNORE_CASE_Y => a.ignore_case = true,
            ids::NO_IGNORE_CASE => a.ignore_case = false,
            ids::INITIAL_TAB => return Err(refused("-T")),
            ids::LABEL => a.label = Some(taken_of(&v)),
            ids::LINE_BUFFERED => a.line_buffered = true,
            ids::LINE_NUMBER => a.line_number = true,
            ids::LINE_REGEXP => a.line_match = true,
            ids::MAX_COUNT => {
                let raw = raw_of(&v);
                match imax(raw) {
                    None => return Err(died("invalid max count")),
                    Some(x) => {
                        a.max_count = match_x(x);
                    }
                }
            }
            ids::NO_FILENAME => a.prefix = PrefixMode::Hide,
            ids::NO_GROUP_SEP => a.sep_off = true,
            ids::NO_MESSAGES => a.suppress_errors = true,
            ids::NULL => a.null_names = true,
            ids::NULL_DATA => a.null_data = true,
            ids::ONLY_MATCHING => a.only_matching = true,
            ids::QUIET => a.quiet = true,
            ids::RECURSIVE => a.recursive = true,
            ids::DEREF_RECURSIVE => {
                // `grep.c:2706`: `case 'R'` falls through to `case 'r'`.
                a.deref_recursive = true;
                a.recursive = true;
            }
            ids::REGEXP => a.pats.push(PatSrc::Inline(raw_of(&v).to_vec())),
            ids::INVERT => a.invert = true,
            ids::TEXT => a.binary = BinMode::Text,
            ids::BINARY => return Err(refused("-U")),
            ids::UNIX_BYTE_OFFSETS => return Err(refused("-u")),
            ids::VERSION => a.display = Some(Display::Version),
            ids::WITH_FILENAME => a.prefix = PrefixMode::Show,
            ids::WORD_REGEXP => a.word = true,
            ids::HELP => a.display = Some(Display::Help),
            _ => {}
        }
    }

    // What `grep.c` does after its option loop (2770-2990). With `options_cut` the core's
    // getopt error is next, so none of it runs (04 §2).
    if ctx.options_cut {
        return Ok(a);
    }
    // `grep.c:2839-2840`: `--version`/`--help` (and an unrecognised `--color=WHEN`, which
    // sets `show_help`) are acted on before the pattern rules, with status 0.
    if a.display.is_some() {
        return Ok(a);
    }
    // `grep.c:2842-2869`: the pattern source. With no `-e`/`-f`, the first operand is the
    // pattern and the rest are files; with them, every operand is a file; with neither,
    // `usage (EXIT_TROUBLE)` prints its Usage and Try lines and nothing else.
    if a.pats.is_empty() {
        let ops = positions(m);
        if ops.is_empty() {
            return Err(UsageError::new(""));
        }
        a.pats
            .push(PatSrc::Inline(operand_pattern(&ops[0], a.matcher)));
        a.operands = ops;
        a.operands.remove(0);
    } else {
        a.operands = positions(m);
    }
    // `grep.c:2911-2915` comes before the patterns are compiled (2977-2990): with `-m 0`
    // the run is over there, so a pattern that will not compile is never reported
    // (`grep -m 0 -E '('` leaves 1 with no message). `-f` files were read inside the
    // option loop (2614-2650), and their I/O errors are still `run()`'s to report. The
    // list mode is the one `run()` uses, `-q` overriding it (2895-2901).
    if a.max_count == Some(0) && eff_list(&a) != ListMode::NonMatching {
        return Ok(a);
    }
    compile_inline(&mut a);
    Ok(a)
}

/// The value of a rejected context length, in the reference's words (`"%s: %s"`).
/// `-m NUM` becomes `max_count` (grep.c:2680-2689, `xstrtoimax`), which `grep.c:2911`
/// compares to zero and 1525 copies to `outleft`. A negative value is kept, not dropped:
/// `grep -m -1` prints every match, because the matched-line branch of `prtext` is not
/// bounded by `outleft` (1421-1430), and prints nothing under `-v`, because the rejected
/// run branch is (`n < outleft`, 1409-1419). Measured, and REVIEW.md finding 6.
fn match_x(x: i64) -> Option<i64> {
    Some(x)
}

fn context_error(v: &[u8]) -> String {
    let t = String::from_utf8_lossy(v).into_owned(); // lint: allow(lossy) a value named in a message
    format!("{}: invalid context length argument", t)
}

/// Which colour a `--color=WHEN` value asks for (`grep.c:2749-2768`, `c_strcasecmp`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Colour {
    Off,
    Auto,
    Always,
    Bad,
}

fn colour_of(v: &[u8]) -> Colour {
    let t = String::from_utf8_lossy(v).to_lowercase(); // lint: allow(lossy) a value named in a message
    if t == "always" || t == "yes" || t == "force" {
        return Colour::Always;
    }
    if t == "never" || t == "no" || t == "none" {
        return Colour::Off;
    }
    if t == "auto" || t == "tty" || t == "if-tty" {
        return Colour::Auto;
    }
    Colour::Bad
}

/// `grep.c:2764-2770`: the operand pattern, with a leading `\-` skipped (the stray-backslash
/// rule for `grep '\-x'`) unless the patterns are fixed strings.
fn operand_pattern(v: &OsString, matcher: Matcher) -> Vec<u8> {
    let b = v.as_encoded_bytes().to_vec();
    if matcher != Matcher::Fixed && b.len() >= 2 && b[0] == b'\\' && b[1] == b'-' {
        return b[1..].to_vec();
    }
    b
}

/// The patterns the `-e`/operand sources ask for, compiled one at a time in the order they
/// were given (`dfasearch.c:159-166`: separate compilation, so `"[\nallo\n]\n"` is an error),
/// and the first failure, which ends the run (grep.c:2991: `exit (EXIT_TROUBLE)`).
/// The list mode as `grep.c` leaves it after its option loop (2895-2901): `-q` overrides
/// `-l`/`-L`. (`run()` repeats this with a stdout that is `/dev/null` as well, which a
/// parse cannot see.)
fn eff_list(a: &GrepArgs) -> ListMode {
    if a.quiet { ListMode::No } else { a.list }
}

fn compile_inline(a: &mut GrepArgs) {
    // `-F` is compiled as the escaped BRE of `fgrep_to_grep_pattern` (`run` and the plan
    // lowering both need its `translated()`), so it is not skipped here.
    let o = PosixOptions {
        dialect: if a.matcher == Matcher::Extended {
            Dialect::Extended
        } else {
            Dialect::Basic
        },
        icase: a.ignore_case,
        multiline: false,
        utf8: a.utf8,
        sed_escapes: false,
    };
    // The inline pattern bytes first (`a.rx` is written while `a.pats` is read).
    let mut pats: Vec<Vec<u8>> = Vec::new();
    for p in &a.pats {
        match p {
            PatSrc::File(_) => {}
            PatSrc::Inline(v) => {
                for one in split_at(crate::matcher::pattern_of(a, v).as_slice(), b"\n") {
                    pats.push(one);
                }
            }
        }
    }
    for pat in &pats {
        // grep's own rules for a repetition with nothing to repeat (api-0.94): the
        // lowering must see what grep matches, and `Engine::build` warns (this
        // compile's warnings are dropped — `run()` prints the engine's, once).
        match PosixRegex::new_dfa(pat, &o) {
            Err(e) => {
                a.error = Some(e.to_string());
                return;
            }
            Ok(r) => a.rx.push(r),
        }
    }
}

/// Split `v` at `sep`, keeping an empty tail after a trailing separator (the reference
/// reads `keys` the same way: a pattern ends at each `\n`).
fn split_at(v: &[u8], sep: &[u8]) -> Vec<Vec<u8>> {
    let mut out: Vec<Vec<u8>> = Vec::new();
    let mut at = 0;
    for i in memchr::memchr_iter(sep[0], v) {
        out.push(v[at..i].to_vec());
        at = i + 1;
    }
    out.push(v[at..].to_vec());
    out
}

#[cfg(test)]
/// Parse `argv` the way a unit test would: through `command()`, panicking if clap refuses.
pub(crate) fn matches_for(argv: &[&str]) -> ArgMatches {
    command()
        .try_get_matches_from(std::iter::once("grep".into()).chain(argv.iter().map(OsString::from)))
        .unwrap_or_else(|e| panic!("clap must accept {argv:?}: {e}"))
}

#[cfg(test)]
/// A `ParseCtx` in the reference container's locale: `testing::run` gives a stage
/// `LC_ALL=C.UTF-8` too (api-0.71), and that is what the goldens and `gnu-diff` run in.
pub(crate) fn ctx_for(argv: &[&str]) -> ParseCtx {
    let mut env = std::collections::BTreeMap::new();
    env.insert(OsString::from("LC_ALL"), OsString::from("C.UTF-8"));
    ParseCtx {
        prog: "grep".into(),
        args: argv.iter().map(OsString::from).collect(),
        env,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The message `parse` refuses a command line with.
    fn refusal(argv: &[&str]) -> String {
        let m = matches_for(argv);
        parse(&m, &ctx_for(argv))
            .err()
            .unwrap_or_else(|| panic!("must refuse {argv:?}"))
            .message
    }

    #[test]
    fn a_number_option_is_a_context_length() {
        // REVIEW.md finding 11: `-NUM` is `--context=NUM`. `get_nondigit_option`
        // (grep.c:2121-2171) joins the digits of one argument into one number, drops leading
        // zeros instead of counting them, and keeps 21 of the rest; 2905-2907 applies the
        // result where an explicit `-A`/`-B` did not speak, and a later number replaces an
        // earlier one (assignment, 2525). All measured against GNU in the container.
        for (argv, want) in [
            (&["-1", "a"][..], Some(1)),
            (&["-12", "a"], Some(12)),
            (&["-1", "-2", "a"], Some(2)),
            (&["-2", "-1", "a"], Some(1)),
            (&["-0", "a"], Some(0)),
            (&["-00000000000000000000001", "a"], Some(1)),
            (&["-w1", "a"], Some(1)),
            (&["-v1", "a"], Some(1)),
            (&["-C", "3", "-1", "a"], Some(1)),
            (&["-1", "-C", "3", "a"], Some(3)),
            (&["-99999999999999999999", "a"], Some(i64::MAX as u64)),
        ] {
            let m = matches_for(argv);
            let a = parse(&m, &ctx_for(argv)).expect("accepted");
            assert_eq!(a.ctx_default, want, "{argv:?}");
        }
        // Past the 21 digits it keeps, the reference refuses the run it named (2163-2167),
        // and an option that takes a value keeps its own: `-A -1` is a bad `-A`.
        assert_eq!(
            refusal(&["-99999999999999999999999", "a"]),
            "999999999999999999999...: invalid context length argument"
        );
        assert_eq!(
            refusal(&["-0099999999999999999999999999", "a"]),
            "999999999999999999999...: invalid context length argument"
        );
        assert_eq!(
            refusal(&["-A", "-1", "a"]),
            "-1: invalid context length argument"
        );
    }

    #[test]
    fn y_is_the_option_that_i_is() {
        // REVIEW.md finding 11: USAGE.md lists `-i, -y`, and `grep.c`'s usage line prints
        // them together. A clap `short_alias` never reaches the option table the core's walk
        // reads, so `-y` is an option of its own that sets the same field.
        for argv in [
            &["-y", "a", "f"][..],
            &["-yw", "a", "f"],
            &["-v", "-y", "a", "f"],
        ] {
            let m = matches_for(argv);
            let a = parse(&m, &ctx_for(argv)).expect("accepted");
            assert!(a.ignore_case, "{argv:?}");
        }
        // It joins the last-wins order of `-i`/`--no-ignore-case`, as measured: the later
        // of the two decides.
        for (argv, want) in [
            (&["-y", "--no-ignore-case", "a", "f"][..], false),
            (&["--no-ignore-case", "-y", "a", "f"], true),
        ] {
            let m = matches_for(argv);
            let a = parse(&m, &ctx_for(argv)).expect("accepted");
            assert_eq!(a.ignore_case, want, "{argv:?}");
        }
    }

    #[test]
    fn each_context_and_max_count_value_is_checked_where_it_stands() {
        // REVIEW.md finding 4: `grep.c` checks the value at its own `case` in the option
        // loop (`-A` 1017-1018, `-B` 1045-1046, `-C` 1111-1112, `-m` 1147-1148), so the
        // first bad value is the one named. Measured against GNU in the container.
        assert_eq!(
            refusal(&["-C", "x", "-C", "y", "a", "f"]),
            "x: invalid context length argument"
        );
        assert_eq!(
            refusal(&["-A", "x", "-A", "1", "a", "f"]),
            "x: invalid context length argument"
        );
        assert_eq!(
            refusal(&["-C", "", "-C", "0", "a", "f"]),
            ": invalid context length argument"
        );
        assert_eq!(
            refusal(&["-m", "x", "-m", "1", "a", "f"]),
            "invalid max count"
        );
        assert_eq!(
            refusal(&["-m", "1", "-m", "x", "a", "f"]),
            "invalid max count"
        );
        // A later value still wins when both read, as each `case` assigns.
        let argv = ["-C", "1", "-C", "3", "a", "f"];
        let a = parse(&matches_for(&argv), &ctx_for(&argv)).expect("parse");
        assert_eq!(a.ctx_default, Some(3));
        let argv = ["-m", "3", "-m", "1", "a", "f"];
        let a = parse(&matches_for(&argv), &ctx_for(&argv)).expect("parse");
        assert_eq!(a.max_count, Some(1));
    }
}
