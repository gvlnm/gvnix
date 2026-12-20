// Option parsing, in GNU's order and wording.
//
// GNU `pr` reads its options with one `getopt_long` loop over the optstring
// "-0123456789D:FJN:S::TW:abcde::fh:i::l:mn::o:rs::tvw:" (src/pr.c, coreutils 9.4):
// the digits accumulate into the old-style column count, operands permute past the
// options, and every value is checked where the loop meets it. This module walks
// `ParseCtx::args` the same way, and every diagnostic is GNU 9.4's exact text
// (each recorded with `cargo xtask gnu-run pr`).
//
// The clap `command()` is a container, not the parser: `parse()` reads `c.args`
// itself. That is what lets `-12` arrive as one column count (clap would split it
// into `-1 -2`), keeps optional values inline-only (GNU never consumes the next
// argument for `-n`, `-e`, `-i`, `-s`, `-S`), and keeps GNU's error order: the core's
// getopt walk (`OPTIONS_IN_ORDER`) reports the option-level errors (unknown option,
// missing value, ambiguous abbreviation), and this scan reports the value errors of
// what it read before them, at exactly the point GNU's loop reached them.
// (`parse`'s `-Q`-style unknown options are skipped silently: the walk already
// reported them and its message is what `pr` prints.)

use std::ffi::OsString;

use gvnix_applet_api::locale::Codeset;
use gvnix_applet_api::prelude::*;

pub(super) const PAGES: &str = "pages";
pub(super) const COLUMNS: &str = "columns";
pub(super) const ACROSS: &str = "across";
pub(super) const SHOW_CONTROL_CHARS: &str = "show-control-chars";
pub(super) const DOUBLE_SPACE: &str = "double-space";
pub(super) const DATE_FORMAT: &str = "date-format";
pub(super) const EXPAND_TABS: &str = "expand-tabs";
pub(super) const FORM_FEED: &str = "form-feed";
pub(super) const HEADER: &str = "header";
pub(super) const OUTPUT_TABS: &str = "output-tabs";
pub(super) const JOIN_LINES: &str = "join-lines";
pub(super) const LENGTH: &str = "length";
pub(super) const MERGE: &str = "merge";
pub(super) const NUMBER_LINES: &str = "number-lines";
pub(super) const FIRST_LINE_NUMBER: &str = "first-line-number";
pub(super) const INDENT: &str = "indent";
pub(super) const NO_FILE_WARNINGS: &str = "no-file-warnings";
pub(super) const SEPARATOR: &str = "separator";
pub(super) const SEP_STRING: &str = "sep-string";
pub(super) const OMIT_HEADER: &str = "omit-header";
pub(super) const OMIT_PAGINATION: &str = "omit-pagination";
pub(super) const SHOW_NONPRINTING: &str = "show-nonprinting";
pub(super) const WIDTH: &str = "width";
pub(super) const PAGE_WIDTH: &str = "page-width";
pub(super) const HELP: &str = "help";
pub(super) const VERSION: &str = "version";
pub(super) const OPERANDS: &str = "operands";

/// The options GNU `pr` declares, as the clap container: every flag of the spec card
/// plus GNU's hidden `-b` (balance the columns, src/pr.c `case 'b'`) and the ten
/// hidden digit shorts (the old-style column count). The help rows are GNU's
/// `--help` rows. Declaring the digits is what makes the core's getopt walk accept
/// `-12` and reject `-12x` with `invalid option -- 'x'`, exactly like glibc.
pub(crate) fn command() -> clap::Command {
    use clap::ArgAction;
    let flag = |id: &'static str, short: Option<char>, long: &'static str, help: &'static str| {
        let a = clap::Arg::new(id)
            .long(long)
            .action(ArgAction::SetTrue)
            .help(help);
        match short {
            Some(s) => a.short(s),
            None => a,
        }
    };
    // An option with a required value: `num_args(1)`; `allow_hyphen_values` so that
    // `pr -l -3` hands "-3" to `-l` like GNU's `getopt` does. `short` is None for the
    // two long-only options (`--pages`, `--columns`).
    let req = |id: &'static str,
               short: Option<char>,
               long: &'static str,
               val: &'static str,
               help: &'static str| {
        let a = clap::Arg::new(id)
            .long(long)
            .num_args(1)
            .value_parser(value_parser!(OsString))
            .allow_hyphen_values(true)
            .value_name(val)
            .help(help);
        match short {
            Some(s) => a.short(s),
            None => a,
        }
    };
    // An option with an inline-only optional value (GNU's `::`): clap never reads it —
    // `parse` takes the glued value from `c.args`; the dispatcher hands the cluster to
    // clap as `-e=8` (lib.rs `INLINE_SHORT_VALUES`), so clap stays quiet.
    let opt = |id: &'static str,
               short: char,
               long: &'static str,
               val: &'static str,
               help: &'static str| {
        clap::Arg::new(id)
            .short(short)
            .long(long)
            .value_name(val)
            .num_args(0..=1)
            .require_equals(true)
            .default_missing_value("")
            .value_parser(value_parser!(OsString))
            .help(help)
    };
    clap::Command::new("pr")
        .about("Paginate or columnate FILE(s) for printing.")
        .override_usage("pr [OPTION]... [FILE]...")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .args_override_self(true)
        .infer_long_args(true)
        .arg(req(PAGES, None, PAGES, "FIRST_PAGE[:LAST_PAGE]",
            "begin [stop] printing with page FIRST_[LAST_]PAGE"))
        .arg(req(COLUMNS, None, COLUMNS, "COLUMN",
            "output COLUMN columns and print columns down, toggling to the next set of columns"))
        .arg(flag(ACROSS, Some('a'), ACROSS,
            "print the columns across rather than down; use with -COLUMN"))
        .arg(flag(SHOW_CONTROL_CHARS, Some('c'), SHOW_CONTROL_CHARS,
            "use hat notation (^G) and octal backslash notation"))
        .arg(flag(DOUBLE_SPACE, Some('d'), DOUBLE_SPACE, "double space the output"))
        .arg(req(DATE_FORMAT, Some('D'), DATE_FORMAT, "FORMAT",
            "use FORMAT for the header date"))
        .arg(opt(EXPAND_TABS, 'e', EXPAND_TABS, "CHAR[WIDTH]",
            "expand input CHARs (TABs) to tab WIDTH (8)"))
        .arg(
            clap::Arg::new(FORM_FEED)
                .short('f')
                .short_alias('F')
                .long(FORM_FEED)
                .action(ArgAction::SetTrue)
                .help("use form feeds instead of newlines to separate pages"),
        )
        .arg(req(HEADER, Some('h'), HEADER, "HEADER",
            "use a centered HEADER instead of filename in page header"))
        .arg(opt(OUTPUT_TABS, 'i', OUTPUT_TABS, "CHAR[WIDTH]",
            "replace spaces with CHARs (TABs) to tab WIDTH (8)"))
        .arg(flag(JOIN_LINES, Some('J'), JOIN_LINES,
            "merge full lines, turns off -W line truncation, no column alignment, allows tab characters to be preserved in output"))
        .arg(req(LENGTH, Some('l'), LENGTH, "PAGE_LENGTH",
            "set the page length to PAGE_LENGTH (66) lines; with -F PAGE_LENGTH or default 63 lines"))
        .arg(flag(MERGE, Some('m'), MERGE,
            "print all files in parallel, one in each column"))
        .arg(opt(NUMBER_LINES, 'n', NUMBER_LINES, "SEP[DIGITS]",
            "number lines, use DIGITS (5) digits, then SEP (TAB)"))
        .arg(req(FIRST_LINE_NUMBER, Some('N'), FIRST_LINE_NUMBER, "NUMBER",
            "start counting with NUMBER at 1st line of first page printed"))
        .arg(req(INDENT, Some('o'), INDENT, "MARGIN",
            "offset each line of output with MARGIN (zero) spaces"))
        .arg(flag(NO_FILE_WARNINGS, Some('r'), NO_FILE_WARNINGS,
            "omit warning when a file cannot be opened"))
        .arg(opt(SEPARATOR, 's', SEPARATOR, "CHAR",
            "separate columns by a single character, default for CHAR is TAB"))
        .arg(opt(SEP_STRING, 'S', SEP_STRING, "STRING",
            "separate columns by STRING; without -S: No column separator"))
        .arg(flag(OMIT_HEADER, Some('t'), OMIT_HEADER,
            "with -e don't print page header or trailer; with -h HEADER use the string HEADER as page header; -t with -F is an error"))
        .arg(flag(OMIT_PAGINATION, Some('T'), OMIT_PAGINATION,
            "omit page headers and trailers, and eliminate pagination by form feeds"))
        .arg(flag(SHOW_NONPRINTING, Some('v'), SHOW_NONPRINTING,
            "use octal backslash notation"))
        .arg(req(WIDTH, Some('w'), WIDTH, "PAGE_WIDTH",
            "set the page width to PAGE_WIDTH (72) characters for multiple text-column output only"))
        .arg(req(PAGE_WIDTH, Some('W'), PAGE_WIDTH, "PAGE_WIDTH",
            "set the page width to PAGE_WIDTH (72) characters always, truncate lines, except -J option is set, no interference with -S or -s"))
        // The help/version options end the scan (the core's getopt table marks them
        // `ends` through the SetTrue id, like `nl`); `parse` turns them into `Display`.
        .arg(
            clap::Arg::new(HELP)
                .long(HELP)
                .action(ArgAction::SetTrue)
                .help("display this help and exit"),
        )
        .arg(
            clap::Arg::new(VERSION)
                .long(VERSION)
                .action(ArgAction::SetTrue)
                .help("output version information and exit"),
        )
        .arg(
            // Every token that is not an option, in GNU's order: file names, the old
            // `+FIRST[:LAST]` page specifications, and the `-COLUMN` runs (which
            // `parse` re-reads here, since clap cannot see glued optional values).
            clap::Arg::new(OPERANDS)
                .num_args(0..)
                .value_parser(value_parser!(OsString)),
        )
        // GNU's hidden digit options and `-b`.
        .arg(
            clap::Arg::new("0123456789")
                .short('0')
                .action(ArgAction::SetTrue)
                .hide(true),
        )
        .args(
            ('1'..='9')
                .map(|c| {
                    let id: &'static str = match c {
                        '1' => "digit-1",
                        '2' => "digit-2",
                        '3' => "digit-3",
                        '4' => "digit-4",
                        '5' => "digit-5",
                        '6' => "digit-6",
                        '7' => "digit-7",
                        '8' => "digit-8",
                        _ => "digit-9",
                    };
                    clap::Arg::new(id)
                        .short(c)
                        .action(ArgAction::SetTrue)
                        .hide(true)
                })
                .chain(std::iter::once(
                    clap::Arg::new("balance")
                        .short('b')
                        .action(ArgAction::SetTrue)
                        .hide(true),
                )),
        )
}

/// How the option loop stopped: GNU prints the help or the version and exits 0 the
/// moment it meets the option (the `case_GETOPT_HELP_CHAR` of the loop).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// Everything `pr` prints by, in GNU's own terms: the fields below are the globals of
/// src/pr.c after the option loop and its translation of the old short options.
#[derive(Clone, Debug, PartialEq)]
pub struct Opts {
    /// `--pages`/`+FIRST[:LAST]`: `first_page_number` (0 = unset) and
    /// `last_page_number` (`u64::MAX` = unset).
    pub first_page: u64,
    pub last_page: u64,
    /// `columns`, once set by `-COLUMN`, `--columns=COLUMN`, or the accumulated digit
    /// run; `None` keeps GNU's default of 1. `explicit_columns` is `is_some()`.
    pub columns: Option<u64>,
    pub across: bool,
    pub show_control_chars: bool,
    pub double_space: bool,
    /// `-D FORMAT`, as written (`-D ''` is `Some(empty)`).
    pub date_format: Option<Vec<u8>>,
    pub untabify_input: bool,
    pub input_tab_char: u8,
    pub chars_per_input_tab: usize,
    pub form_feed: bool,
    pub tabify_output: bool,
    pub output_tab_char: u8,
    pub chars_per_output_tab: usize,
    pub join_lines: bool,
    pub lines_per_page: i64,
    pub merge: bool,
    pub numbered_lines: bool,
    pub number_separator: u8,
    pub chars_per_number: usize,
    pub start_line_num: i64,
    pub skip_count: bool,
    pub margin: i64,
    pub ignore_failed_opens: bool,
    /// GNU's `old_options`/`old_w`/`old_s` triad, translated after the loop.
    pub old_options: bool,
    pub old_w: bool,
    pub old_s: bool,
    pub use_col_separator: bool,
    pub col_sep_string: Option<Vec<u8>>,
    /// `col_sep_length` (GNU keeps it beside the string).
    pub col_sep_length: usize,
    /// `-h HEADER` (`custom_header`).
    pub custom_header: Option<Vec<u8>>,
    pub balance_columns: bool,
    pub chars_per_line: i64,
    pub truncate_lines: bool,
    /// `-t`/`-T` clear it (`extremities`).
    pub extremities: bool,
    pub keep_ff: bool,
    pub show_nonprinting: bool,
}

impl Default for Opts {
    fn default() -> Self {
        Opts {
            first_page: 0,
            last_page: u64::MAX,
            columns: None,
            across: false,
            show_control_chars: false,
            double_space: false,
            date_format: None,
            untabify_input: false,
            input_tab_char: b'\t',
            chars_per_input_tab: 8,
            form_feed: false,
            tabify_output: false,
            output_tab_char: b'\t',
            chars_per_output_tab: 8,
            join_lines: false,
            lines_per_page: 66,
            merge: false,
            numbered_lines: false,
            number_separator: b'\t',
            chars_per_number: 5,
            start_line_num: 1,
            skip_count: true,
            margin: 0,
            ignore_failed_opens: false,
            old_options: false,
            old_w: false,
            old_s: false,
            use_col_separator: false,
            col_sep_string: None,
            col_sep_length: 0,
            custom_header: None,
            balance_columns: false,
            chars_per_line: 72,
            truncate_lines: false,
            extremities: true,
            keep_ff: false,
            show_nonprinting: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PrArgs {
    /// `--help`/`--version`, printed by `run` before anything else.
    pub display: Option<Display>,
    pub opts: Opts,
    pub files: Vec<OsString>,
}

/// GNU `pr --help`: the text of `usage (0)`, on stdout, exit 0: GNU coreutils 9.4's,
/// verbatim, as the reference image prints it (its C locale, so the translation-project
/// line is in). Recorded with `cargo xtask gnu-run pr -- --help`; the shape of
/// `applets/expr`'s `help_text`. Card §2: GNU's text, not clap's generated table.
pub const HELP_TEXT: &str = r#"Usage: pr [OPTION]... [FILE]...
Paginate or columnate FILE(s) for printing.

With no FILE, or when FILE is -, read standard input.

Mandatory arguments to long options are mandatory for short options too.
  +FIRST_PAGE[:LAST_PAGE], --pages=FIRST_PAGE[:LAST_PAGE]
                    begin [stop] printing with page FIRST_[LAST_]PAGE
  -COLUMN, --columns=COLUMN
                    output COLUMN columns and print columns down,
                    unless -a is used. Balance number of lines in the
                    columns on each page
  -a, --across      print columns across rather than down, used together
                    with -COLUMN
  -c, --show-control-chars
                    use hat notation (^G) and octal backslash notation
  -d, --double-space
                    double space the output
  -D, --date-format=FORMAT
                    use FORMAT for the header date
  -e[CHAR[WIDTH]], --expand-tabs[=CHAR[WIDTH]]
                    expand input CHARs (TABs) to tab WIDTH (8)
  -F, -f, --form-feed
                    use form feeds instead of newlines to separate pages
                    (by a 3-line page header with -F or a 5-line header
                    and trailer without -F)
  -h, --header=HEADER
                    use a centered HEADER instead of filename in page header,
                    -h "" prints a blank line, don't use -h""
  -i[CHAR[WIDTH]], --output-tabs[=CHAR[WIDTH]]
                    replace spaces with CHARs (TABs) to tab WIDTH (8)
  -J, --join-lines  merge full lines, turns off -W line truncation, no column
                    alignment, --sep-string[=STRING] sets separators
  -l, --length=PAGE_LENGTH
                    set the page length to PAGE_LENGTH (66) lines
                    (default number of lines of text 56, and with -F 63).
                    implies -t if PAGE_LENGTH <= 10
  -m, --merge       print all files in parallel, one in each column,
                    truncate lines, but join lines of full length with -J
  -n[SEP[DIGITS]], --number-lines[=SEP[DIGITS]]
                    number lines, use DIGITS (5) digits, then SEP (TAB),
                    default counting starts with 1st line of input file
  -N, --first-line-number=NUMBER
                    start counting with NUMBER at 1st line of first
                    page printed (see +FIRST_PAGE)
  -o, --indent=MARGIN
                    offset each line with MARGIN (zero) spaces, do not
                    affect -w or -W, MARGIN will be added to PAGE_WIDTH
  -r, --no-file-warnings
                    omit warning when a file cannot be opened
  -s[CHAR], --separator[=CHAR]
                    separate columns by a single character, default for CHAR
                    is the <TAB> character without -w and 'no char' with -w.
                    -s[CHAR] turns off line truncation of all 3 column
                    options (-COLUMN|-a -COLUMN|-m) except -w is set
  -S[STRING], --sep-string[=STRING]
                    separate columns by STRING,
                    without -S: Default separator <TAB> with -J and <space>
                    otherwise (same as -S" "), no effect on column options
  -t, --omit-header  omit page headers and trailers;
                     implied if PAGE_LENGTH <= 10
  -T, --omit-pagination
                    omit page headers and trailers, eliminate any pagination
                    by form feeds set in input files
  -v, --show-nonprinting
                    use octal backslash notation
  -w, --width=PAGE_WIDTH
                    set page width to PAGE_WIDTH (72) characters for
                    multiple text-column output only, -s[char] turns off (72)
  -W, --page-width=PAGE_WIDTH
                    set page width to PAGE_WIDTH (72) characters always,
                    truncate lines, except -J option is set, no interference
                    with -S or -s
      --help        display this help and exit
      --version     output version information and exit

GNU coreutils online help: <https://www.gnu.org/software/coreutils/>
Report any translation bugs to <https://translationproject.org/team/>
Full documentation <https://www.gnu.org/software/coreutils/pr>
or available locally via: info '(coreutils) pr invocation'
"#;

pub fn help_text() -> String {
    HELP_TEXT.to_owned()
}

/// GNU `pr --version`: the core's text (08 §2, api-0.137): the reference's version in its
/// shape; ours is `pr --gvnix-version`.
pub fn version_text() -> String {
    gvnix_applet_api::version_text(&<crate::Pr as gvnix_applet_api::AppletImpl>::META)
}

/// GNU's `quote()` (gnulib): the text always in ‘…’ (the failed-`fopen` diagnostic uses
/// `quotef()`, which prints the simple name bare; `StageIo::soft_error` prints that).
/// GNU's `quote()`: the `locale` quoting style of the api's `quotearg` port —
/// `‘…’` in a UTF-8 locale, `'…'` in the C locale, and every non-printable byte as
/// `\NNN` (so a multibyte character's bytes never reach the message as raw bytes).
fn quote(s: &[u8]) -> String {
    let out = gnu::quotearg(s, gnu::QuotingStyle::Locale, b"", Codeset::current());
    String::from_utf8(out).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

/// The plain `'…'` quoting of lib/xstrtol-error.c's messages.
fn plain_quote(s: &[u8]) -> String {
    format!("'{}'", String::from_utf8_lossy(s))
}

/// GNU's `error (EXIT_FAILURE, …)` on its own: a diagnostic with no `Try` line.
fn fatal(message: String) -> UsageError {
    UsageError::fatal(message, 1)
}

/// GNU's `error (…) + usage (EXIT_FAILURE)`: a diagnostic with the `Try` line.
fn usage(message: String) -> UsageError {
    UsageError::new(message)
}

/// glibc's `strerror (ERANGE)` and `strerror (EOVERFLOW)`.
const ERANGE_MSG: &str = "Numerical result out of range";
const EOVERFLOW_MSG: &str = "Value too large for defined data type";

// ---------------------------------------------------------------------------
// GNU's numeric readers
// ---------------------------------------------------------------------------

/// `xdectoimax`/`getoptnum` (lib/xdectoimax.c, src/pr.c:1185): signed decimal, base
/// 10, no suffixes, `min <= v <= INT_MAX`; on error GNU prints
/// `error (EXIT_FAILURE, errno, "%s: %s", err, quote (n_str))`.
fn getoptnum(s: &[u8], min: i64, what: &str) -> Result<i64, UsageError> {
    // `__xstrtol`: skip whitespace, optional sign, digits; anything left over is a
    // suffix error; no digits at all is invalid.
    let mut i = 0;
    while i < s.len() && (s[i] as char).is_ascii_whitespace() {
        i += 1;
    }
    let mut neg = false;
    if i < s.len() && (s[i] == b'-' || s[i] == b'+') {
        neg = s[i] == b'-';
        i += 1;
    }
    let digits = i;
    let mut v: i128 = 0;
    let mut overflow = false;
    while i < s.len() && s[i].is_ascii_digit() {
        match v
            .checked_mul(10)
            .and_then(|v| v.checked_add((s[i] - b'0') as i128))
        {
            Some(nv) => v = nv,
            None => overflow = true,
        }
        i += 1;
    }
    if i == digits {
        // LONGINT_INVALID (errno 0: the message carries no errno text).
        return Err(fatal(format!("{}: {}", what, quote(s))));
    }
    if neg {
        v = -v;
    }
    // errno selection, exactly as xdectoimax does it: strtol overflow saturates;
    // out-of-[min, INT_MAX] picks EOVERFLOW outside the INT range and ERANGE inside;
    // a suffix without overflow leaves errno 0 (still a fatal error);
    // in range with no suffix is valid.
    if i < s.len() {
        // LONGINT_INVALID_SUFFIX_CHAR and _WITH_OVERFLOW both leave errno 0: the
        // message carries no errno text.
        return Err(fatal(format!("{}: {}", what, quote(s))));
    }
    let out_of_range = v < min as i128 || v > i32::MAX as i128;
    let errno: Option<&str> = if overflow || v > i128::from(i64::MAX) || v < i128::from(i64::MIN) {
        Some(EOVERFLOW_MSG)
    } else if out_of_range {
        // The INT-range heuristic of xdectoint.c: |tnum| > INT_MAX/2 is a type
        // overflow (EOVERFLOW), anything else is ERANGE.
        if v > i32::MAX as i128 / 2 || v < i32::MIN as i128 / 2 {
            Some(EOVERFLOW_MSG)
        } else {
            Some(ERANGE_MSG)
        }
    } else {
        None
    };
    match errno {
        Some(e) => Err(fatal(format!("{}: {}: {}", what, quote(s), e))),
        None => {
            // In range, no suffix: the accumulated value is exact.
            let mut v = 0i64;
            let mut k = digits;
            if k < s.len() && (s[k] == b'-' || s[k] == b'+') {
                k += 1;
            }
            while k < i {
                v = v.wrapping_mul(10).wrapping_add((s[k] - b'0') as i64);
                k += 1;
            }
            if neg {
                v = -v;
            }
            Ok(v)
        }
    }
}

/// `xstrtoumax(s, &p, 10, &v, "")` (lib/xstrtol.c), for the `--pages` arguments:
/// leading whitespace is skipped, a leading `-` is invalid, overflow saturates and is
/// reported, a suffix is reported separately. The returned error is what
/// xstrtol-error.c would turn into GNU's message.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NumErr {
    Ok,
    Invalid,
    Overflow,
    Suffix,
}

fn xstrtoumax(s: &[u8]) -> (NumErr, u64, &[u8]) {
    let mut i = 0;
    while i < s.len() && (s[i] as char).is_ascii_whitespace() {
        i += 1;
    }
    if i < s.len() && s[i] == b'-' {
        return (NumErr::Invalid, 0, s);
    }
    let (v, rest, overflow) = scan_uint(&s[i..]);
    let digits = s.len() - rest.len();
    // GNU xstrtol: no digits at all (including the empty string) is LONGINT_INVALID;
    // Suffix means digits were parsed but trailing characters remain.
    let err = if overflow {
        NumErr::Overflow
    } else if digits == 0 {
        NumErr::Invalid
    } else if digits < s.len() {
        NumErr::Suffix
    } else {
        NumErr::Ok
    };
    (err, v, rest)
}

/// Whitespace, `+`/`-`, digits — unsigned digits only. Returns the value, the
/// remaining bytes, and whether the digits overflowed `u64`.
fn scan_uint(s: &[u8]) -> (u64, &[u8], bool) {
    let mut i = 0;
    let mut neg = false;
    if !s.is_empty() && (s[0] == b'-' || s[0] == b'+') {
        neg = s[0] == b'-';
        i = 1;
    }
    let mut v: u64 = 0;
    let mut overflow = false;
    while i < s.len() && s[i].is_ascii_digit() {
        match v
            .checked_mul(10)
            .and_then(|v| v.checked_add((s[i] - b'0') as u64))
        {
            Some(nv) => v = nv,
            None => overflow = true,
        }
        i += 1;
    }
    let _ = neg;
    (v, &s[i..], overflow)
}

/// GNU's `getoptarg` (src/pr.c:1168): the `CHAR[WIDTH]` of `-e`, `-i`, `-n`. The first
/// byte is the character unless it is a digit (then it stays the default TAB); the
/// rest must be a single positive integer ≤ INT_MAX. Errors carry the `Try` line, and
/// the quoted text is what follows the character.
fn getoptarg(arg: &[u8], c: char) -> Result<(Option<u8>, Option<usize>), UsageError> {
    if arg.is_empty() {
        return Err(usage(format!("'-{c}': Invalid argument: {}", quote(arg))));
    }
    // GNU: `if (!ISDIGIT (*arg)) *character = *arg++;` — a leading digit means the
    // whole argument is the number and the caller's default separator char stays.
    let character = if arg[0].is_ascii_digit() {
        None
    } else {
        Some(arg[0])
    };
    let rest = if arg[0].is_ascii_digit() {
        arg
    } else {
        &arg[1..]
    };
    if rest.is_empty() {
        return Ok((character, None));
    }
    // xstrtol on the rest (signed, suffixes ""), then `tmp_long <= 0` is invalid and
    // `INT_MAX < tmp_long` overflows.
    let mut i = 0;
    while i < rest.len() && (rest[i] as char).is_ascii_whitespace() {
        i += 1;
    }
    let mut neg = false;
    if i < rest.len() && (rest[i] == b'-' || rest[i] == b'+') {
        neg = rest[i] == b'-';
        i += 1;
    }
    let digits = i;
    let mut v: i128 = 0;
    let mut overflow = false;
    while i < rest.len() && rest[i].is_ascii_digit() {
        match v
            .checked_mul(10)
            .and_then(|v| v.checked_add((rest[i] - b'0') as i128))
        {
            Some(nv) => v = nv,
            None => overflow = true,
        }
        i += 1;
    }
    let no_digits = i == digits;
    let suffix = i < rest.len();
    if neg {
        v = -v;
    }
    let invalid = no_digits || suffix || v <= 0;
    let too_big = overflow || v > i128::from(i32::MAX);
    if invalid || too_big {
        let errno = if too_big { EOVERFLOW_MSG } else { "" };
        return Err(usage(format!(
            "'-{c}' extra characters or invalid number in the argument: {}{}",
            quote(rest),
            if errno.is_empty() {
                String::new()
            } else {
                format!(": {errno}")
            }
        )));
    }
    Ok((character, Some(v as usize)))
}

/// lib/xstrtol-error.c's messages: `invalid NAME argument '…'`,
/// `invalid suffix in NAME argument '…'`, `NAME argument '…' too large`, where NAME is
/// `--pages` for the long option and `+` for the old `+FIRST[:LAST]` operands.
fn xstrtol_fatal(err: NumErr, name: &str, arg: &[u8]) -> UsageError {
    let msg = match err {
        NumErr::Invalid => format!("invalid {name} argument {}", plain_quote(arg)),
        NumErr::Suffix => format!("invalid suffix in {name} argument {}", plain_quote(arg)),
        NumErr::Overflow => format!("{name} argument {} too large", plain_quote(arg)),
        // Callers filter `Ok` out before they get here; keep a typed message anyway.
        NumErr::Ok => format!("invalid {name} argument {}", plain_quote(arg)),
    };
    fatal(msg)
}

/// GNU's `first_last_page` (src/pr.c:801) for the old `+FIRST[:LAST]` operand:
/// `Ok(None)` is "not a page specification" (the token is then a file name), `Err` is
/// GNU's fatal xstrtol diagnostic, `Some` the page pair.
fn first_last_page(s: &[u8]) -> Result<Option<(u64, u64)>, UsageError> {
    let (err, first, rest) = xstrtoumax(s);
    if err != NumErr::Ok && err != NumErr::Suffix {
        return Err(xstrtol_fatal(err, "+", s));
    }
    if rest.len() == s.len() || first == 0 {
        return Ok(None);
    }
    let mut rest = rest;
    let mut last = u64::MAX;
    // GNU reads `*p` directly: an empty rest is the NUL terminator, not `:`.
    if rest.first() == Some(&b':') {
        let p1 = &rest[1..];
        let (err, l, r) = xstrtoumax(p1);
        if err != NumErr::Ok {
            return Err(xstrtol_fatal(err, "+", s));
        }
        if r.len() == p1.len() || l < first {
            return Ok(None);
        }
        last = l;
        rest = r;
    }
    if !rest.is_empty() {
        return Ok(None);
    }
    Ok(Some((first, last)))
}

/// The `--pages=FIRST[:LAST]` case: "not a page specification" is instead GNU's
/// fatal `invalid page range ‘…’`.
fn pages_option(optarg: &[u8]) -> Result<(u64, u64), UsageError> {
    let (err, first, rest) = xstrtoumax(optarg);
    if err != NumErr::Ok && err != NumErr::Suffix {
        return Err(xstrtol_fatal(err, "--pages", optarg));
    }
    let bad = || fatal(format!("invalid page range {}", quote(optarg)));
    if rest.len() == optarg.len() || first == 0 {
        return Err(bad());
    }
    let mut rest = rest;
    let mut last = u64::MAX;
    // GNU reads `*p` directly: an empty rest is the NUL terminator, not `:`.
    if rest.first() == Some(&b':') {
        let p1 = &rest[1..];
        let (err, l, r) = xstrtoumax(p1);
        if err != NumErr::Ok {
            return Err(xstrtol_fatal(err, "--pages", optarg));
        }
        if r.len() == p1.len() || l < first {
            return Err(bad());
        }
        last = l;
        rest = r;
    }
    if !rest.is_empty() {
        return Err(bad());
    }
    Ok((first, last))
}

/// `parse_column_count` (src/pr.c:839): `getoptnum (s, 1, &columns, _("invalid number
/// of columns"))`.
fn parse_column_count(s: &[u8]) -> Result<u64, UsageError> {
    getoptnum(s, 1, "invalid number of columns").map(|v| v as u64)
}

/// GNU's `separator_string`: `-S STRING` with an INT_MAX-length check.
fn separator_string(s: &[u8], o: &mut Opts) -> Result<(), UsageError> {
    if s.len() > i32::MAX as usize {
        return Err(fatal("integer overflow".to_string()));
    }
    o.col_sep_length = s.len();
    o.col_sep_string = Some(s.to_vec());
    Ok(())
}

// ---------------------------------------------------------------------------
// The option loop
// ---------------------------------------------------------------------------

/// The scan's state: GNU's `main` locals plus the globals the loop sets.
struct Scan {
    o: Opts,
    files: Vec<OsString>,
    /// GNU's `column_count_string`/`n_digits`: the accumulated digit run of the
    /// old-style column count. `None` = not allocated yet (GNU's `nullptr`).
    digits: Option<Vec<u8>>,
    n_digits: usize,
    display: Option<Display>,
}

/// The `switch (c)` body of GNU's loop, for one option letter or long name, given its
/// inline-or-next value. `value` is `None` when the option had no argument.
impl Scan {
    fn set_option(&mut self, name: &str, value: Option<&[u8]>) -> Result<(), UsageError> {
        let o = &mut self.o;
        match name {
            PAGES => {
                // `--pages=FIRST[:LAST]`: "not a page specification" is GNU's fatal
                // `invalid page range ‘…’`, and the value diagnostics name `--pages`
                // (lib/xstrtol-error.c), never the `+` form.
                let (first, last) = pages_option(value.unwrap_or_default())?;
                o.first_page = first;
                o.last_page = last;
                Ok(())
            }
            COLUMNS => {
                let Some(optarg) = value else {
                    return Err(fatal("'--columns=COLUMN' missing argument".to_string()));
                };
                o.columns = Some(parse_column_count(optarg)?);
                // A prior short-form column count is overridden (src/pr.c:936).
                self.digits = None;
                self.n_digits = 0;
                Ok(())
            }
            ACROSS => {
                o.across = true;
                // `-a` turns storing_columns off: GNU sets the global directly; the
                // engine derives the same thing from `across`.
                Ok(())
            }
            "balance" => {
                o.balance_columns = true;
                Ok(())
            }
            SHOW_CONTROL_CHARS => {
                o.show_control_chars = true;
                Ok(())
            }
            DOUBLE_SPACE => {
                o.double_space = true;
                Ok(())
            }
            DATE_FORMAT => {
                o.date_format = Some(value.unwrap_or_default().to_vec());
                Ok(())
            }
            EXPAND_TABS => {
                if let Some(optarg) = value {
                    let (ch, n) = getoptarg(optarg, 'e')?;
                    if let Some(ch) = ch {
                        o.input_tab_char = ch;
                    }
                    if let Some(n) = n {
                        o.chars_per_input_tab = n;
                    }
                }
                o.untabify_input = true;
                Ok(())
            }
            FORM_FEED => {
                o.form_feed = true;
                Ok(())
            }
            HEADER => {
                o.custom_header = Some(value.unwrap_or_default().to_vec());
                Ok(())
            }
            OUTPUT_TABS => {
                if let Some(optarg) = value {
                    let (ch, n) = getoptarg(optarg, 'i')?;
                    if let Some(ch) = ch {
                        o.output_tab_char = ch;
                    }
                    if let Some(n) = n {
                        o.chars_per_output_tab = n;
                    }
                }
                o.tabify_output = true;
                Ok(())
            }
            JOIN_LINES => {
                o.join_lines = true;
                Ok(())
            }
            LENGTH => {
                o.lines_per_page = getoptnum(
                    value.unwrap_or_default(),
                    1,
                    "'-l PAGE_LENGTH' invalid number of lines",
                )?;
                Ok(())
            }
            MERGE => {
                o.merge = true;
                Ok(())
            }
            NUMBER_LINES => {
                o.numbered_lines = true;
                if let Some(optarg) = value {
                    let (ch, n) = getoptarg(optarg, 'n')?;
                    if let Some(ch) = ch {
                        o.number_separator = ch;
                    }
                    if let Some(n) = n {
                        o.chars_per_number = n;
                    }
                }
                Ok(())
            }
            FIRST_LINE_NUMBER => {
                o.skip_count = false;
                o.start_line_num = getoptnum(
                    value.unwrap_or_default(),
                    i32::MIN as i64,
                    "'-N NUMBER' invalid starting line number",
                )?;
                Ok(())
            }
            INDENT => {
                o.margin = getoptnum(
                    value.unwrap_or_default(),
                    0,
                    "'-o MARGIN' invalid line offset",
                )?;
                Ok(())
            }
            NO_FILE_WARNINGS => {
                o.ignore_failed_opens = true;
                Ok(())
            }
            SEPARATOR => {
                o.old_options = true;
                o.old_s = true;
                if !o.use_col_separator
                    && let Some(optarg) = value
                {
                    separator_string(optarg, o)?;
                }
                Ok(())
            }
            SEP_STRING => {
                // -S dominates -s: reset, then take this one (src/pr.c:1005).
                o.old_s = false;
                o.col_sep_string = Some(Vec::new());
                o.col_sep_length = 0;
                if let Some(optarg) = value {
                    separator_string(optarg, o)?;
                }
                o.use_col_separator = true;
                Ok(())
            }
            OMIT_HEADER => {
                o.extremities = false;
                o.keep_ff = true;
                Ok(())
            }
            OMIT_PAGINATION => {
                o.extremities = false;
                o.keep_ff = false;
                Ok(())
            }
            SHOW_NONPRINTING => {
                o.show_nonprinting = true;
                Ok(())
            }
            WIDTH => {
                o.old_options = true;
                o.old_w = true;
                let tmp = getoptnum(
                    value.unwrap_or_default(),
                    1,
                    "'-w PAGE_WIDTH' invalid number of characters",
                )?;
                if !o.truncate_lines {
                    o.chars_per_line = tmp;
                }
                Ok(())
            }
            PAGE_WIDTH => {
                o.old_w = false;
                o.truncate_lines = true;
                o.chars_per_line = getoptnum(
                    value.unwrap_or_default(),
                    1,
                    "'-W PAGE_WIDTH' invalid number of characters",
                )?;
                Ok(())
            }
            HELP | VERSION | OPERANDS => Ok(()),
            _ => Ok(()), // the core's walk already reported unknown options
        }
    }

    /// GNU's digit branch: accumulate one digit of the old-style column count.
    fn push_digit(&mut self, c: u8) {
        let buf = self.digits.get_or_insert_with(Vec::new);
        if self.n_digits < buf.len() {
            buf[self.n_digits] = c;
        } else {
            buf.push(c);
        }
        self.n_digits += 1;
    }
}

/// GNU's option loop over `c.args` (the `while (true)` of src/pr.c:881), followed by
/// its post-loop translations. `c.options_cut` is GNU's exit at the first bad option:
/// the core reports that option itself, so the post-loop steps (which GNU never
/// reaches when the loop dies) are skipped.
pub fn parse(m: &clap::ArgMatches, c: &ParseCtx) -> Result<PrArgs, UsageError> {
    let _ = m; // the container: `parse` reads `c.args`, GNU's own way (module note above)
    let args: Vec<&[u8]> = c.args.iter().map(|a| a.as_encoded_bytes()).collect();
    let mut s = Scan {
        o: Opts::default(),
        files: Vec::new(),
        digits: None,
        n_digits: 0,
        display: None,
    };
    let table = gvnix_applet_api::getopt::OptTable::new(&command());
    let mut idx = 0;
    let mut rest_are_files = false;
    while idx < args.len() {
        let a = args[idx];
        if rest_are_files {
            s.files.push(os(args[idx]));
            idx += 1;
            continue;
        }
        if a == b"--" {
            rest_are_files = true;
            idx += 1;
            continue;
        }
        if a.starts_with(b"--") && a.len() > 2 {
            idx += 1;
            let (name, inline) = match a[2..].iter().position(|&b| b == b'=') {
                Some(p) => (&a[2..2 + p], Some(&a[2 + p + 1..])),
                None => (&a[2..], None),
            };
            let name = String::from_utf8_lossy(name).into_owned();
            match table.lookup_long(&name) {
                gvnix_applet_api::getopt::LongMatch::Found(full, _kind) => {
                    if full == HELP {
                        s.display = Some(Display::Help);
                        break;
                    }
                    if full == VERSION {
                        s.display = Some(Display::Version);
                        break;
                    }
                    // A required value that is not inlined comes from the next token
                    // (GNU's getopt; the core's walk verified it exists). An absent
                    // value means the walk failed on this token: skip it, since GNU
                    // died before its own check ran.
                    let required = matches!(
                        full.as_str(),
                        PAGES
                            | COLUMNS
                            | DATE_FORMAT
                            | HEADER
                            | LENGTH
                            | FIRST_LINE_NUMBER
                            | INDENT
                            | WIDTH
                            | PAGE_WIDTH
                    );
                    let value = match inline {
                        Some(v) => Some(v),
                        None if required => {
                            if idx < args.len() {
                                let v = args[idx];
                                idx += 1;
                                Some(v)
                            } else {
                                None
                            }
                        }
                        None => None,
                    };
                    if value.is_none() && required {
                        continue;
                    }
                    s.set_option(&full, value)?;
                }
                gvnix_applet_api::getopt::LongMatch::Ambiguous(_)
                | gvnix_applet_api::getopt::LongMatch::None => {
                    // The core's walk already reported the abbreviation problem;
                    // GNU died here, so nothing after this token runs.
                    break;
                }
            }
            continue;
        }
        if a.len() > 1 && a[0] == b'-' && a[1] != b'-' {
            // A short cluster: GNU's getopt walks it one letter at a time.
            let mut j = 1;
            while j < a.len() {
                let ch = a[j];
                if ch.is_ascii_digit() {
                    s.push_digit(ch);
                    j += 1;
                    continue;
                }
                s.n_digits = 0;
                let rest = &a[j + 1..];
                // The glue rules of GNU's `getopt`:
                //   `::` (e i n s S): the glued rest is the value; an empty rest means
                //     the token ended at the letter, so there is no value at all
                //     (optarg == NULL — GNU's getopt never yields an empty one);
                //   `:`  (D h l N o w W): the glued rest, else the next token.
                // A missing value means the walk failed on this token: skip the option.
                match ch {
                    b'a' => {
                        s.set_option(ACROSS, None)?;
                        j += 1;
                    }
                    b'b' => {
                        s.set_option("balance", None)?;
                        j += 1;
                    }
                    b'c' => {
                        s.set_option(SHOW_CONTROL_CHARS, None)?;
                        j += 1;
                    }
                    b'd' => {
                        s.set_option(DOUBLE_SPACE, None)?;
                        j += 1;
                    }
                    b'f' | b'F' => {
                        s.set_option(FORM_FEED, None)?;
                        j += 1;
                    }
                    b'J' => {
                        s.set_option(JOIN_LINES, None)?;
                        j += 1;
                    }
                    b'm' => {
                        s.set_option(MERGE, None)?;
                        j += 1;
                    }
                    b'r' => {
                        s.set_option(NO_FILE_WARNINGS, None)?;
                        j += 1;
                    }
                    b't' => {
                        s.set_option(OMIT_HEADER, None)?;
                        j += 1;
                    }
                    b'T' => {
                        s.set_option(OMIT_PAGINATION, None)?;
                        j += 1;
                    }
                    b'v' => {
                        s.set_option(SHOW_NONPRINTING, None)?;
                        j += 1;
                    }
                    // Optional-value options: the glued rest is the value; empty glue
                    // means the token ended at the letter (no value).
                    b'e' => {
                        s.set_option(EXPAND_TABS, (!rest.is_empty()).then_some(rest))?;
                        j = a.len();
                    }
                    b'i' => {
                        s.set_option(OUTPUT_TABS, (!rest.is_empty()).then_some(rest))?;
                        j = a.len();
                    }
                    b'n' => {
                        s.set_option(NUMBER_LINES, (!rest.is_empty()).then_some(rest))?;
                        j = a.len();
                    }
                    b's' => {
                        s.set_option(SEPARATOR, (!rest.is_empty()).then_some(rest))?;
                        j = a.len();
                    }
                    b'S' => {
                        s.set_option(SEP_STRING, (!rest.is_empty()).then_some(rest))?;
                        j = a.len();
                    }
                    // Required-value options: the glued rest, else the next token; when
                    // neither exists the walk reported the missing value.
                    b'D' => {
                        if let Some(v) = short_value(&args, &mut idx, rest) {
                            s.set_option(DATE_FORMAT, Some(v))?;
                        }
                        j = a.len();
                    }
                    b'h' => {
                        if let Some(v) = short_value(&args, &mut idx, rest) {
                            s.set_option(HEADER, Some(v))?;
                        }
                        j = a.len();
                    }
                    b'l' => {
                        if let Some(v) = short_value(&args, &mut idx, rest) {
                            s.set_option(LENGTH, Some(v))?;
                        }
                        j = a.len();
                    }
                    b'N' => {
                        if let Some(v) = short_value(&args, &mut idx, rest) {
                            s.set_option(FIRST_LINE_NUMBER, Some(v))?;
                        }
                        j = a.len();
                    }
                    b'o' => {
                        if let Some(v) = short_value(&args, &mut idx, rest) {
                            s.set_option(INDENT, Some(v))?;
                        }
                        j = a.len();
                    }
                    b'w' => {
                        if let Some(v) = short_value(&args, &mut idx, rest) {
                            s.set_option(WIDTH, Some(v))?;
                        }
                        j = a.len();
                    }
                    b'W' => {
                        if let Some(v) = short_value(&args, &mut idx, rest) {
                            s.set_option(PAGE_WIDTH, Some(v))?;
                        }
                        j = a.len();
                    }
                    _ => {
                        // Unknown: the core's walk reported it (its message is what
                        // `pr` prints); GNU died in `default: usage (EXIT_FAILURE)`.
                        j += 1;
                    }
                }
            }
            idx += 1;
            continue;
        }
        // GNU's case 1: a non-option argument. `+FIRST[:LAST]` is a page
        // specification while no --pages has been read; otherwise (and everything
        // after) it is a file name.
        if s.o.first_page == 0 && a.first() == Some(&b'+') {
            match first_last_page(&a[1..])? {
                Some((first, last)) => {
                    s.o.first_page = first;
                    s.o.last_page = last;
                }
                None => s.files.push(os(a)),
            }
        } else {
            s.files.push(os(a));
        }
        idx += 1;
    }

    if c.options_cut {
        // GNU never got here: the bad option above stopped the loop. Only the
        // pre-loop state matters, and the core is printing its own diagnostic.
        return Ok(PrArgs {
            display: s.display,
            opts: s.o,
            files: s.files,
        });
    }

    // After the loop: the accumulated digit count becomes the column count, GNU
    // then translates the old short options (src/pr.c:1102).
    if let Some(digits) = &s.digits {
        s.o.columns = Some(parse_column_count(digits)?);
    }
    if s.o.date_format.is_none() {
        // GNU consults POSIXLY_CORRECT (and the hard locale) here; gvnix keeps the
        // one format every environment prints (see NOTES.md).
        s.o.date_format = Some(b"%Y-%m-%d %H:%M".to_vec());
    }
    if s.o.first_page == 0 {
        s.o.first_page = 1;
    }
    if s.o.merge && s.o.columns.is_some() {
        return Err(fatal(
            "cannot specify number of columns when printing in parallel".to_string(),
        ));
    }
    if s.o.merge && s.o.across {
        return Err(fatal(
            "cannot specify both printing across and printing in parallel".to_string(),
        ));
    }
    if s.o.old_options {
        if s.o.old_w {
            if s.o.merge || s.o.columns.is_some() {
                // activate -W
                s.o.truncate_lines = true;
                if s.o.old_s {
                    // HP-UX and SunOS: -s = no separator; activate -S
                    s.o.use_col_separator = true;
                }
            } else {
                // old -w sets width with columns only; activate -J
                s.o.join_lines = true;
            }
        } else if !s.o.use_col_separator && s.o.old_s && (s.o.merge || s.o.columns.is_some()) {
            if !s.o.truncate_lines {
                // old -s (without -w and -W) annuls column alignment, uses
                // fields, activate -J
                s.o.join_lines = true;
                if s.o.col_sep_length > 0 {
                    // activate -S
                    s.o.use_col_separator = true;
                }
            } else {
                // with -W: HP-UX and SunOS: -s = no separator; activate -S
                s.o.use_col_separator = true;
            }
        }
    }
    Ok(PrArgs {
        display: s.display,
        opts: s.o,
        files: s.files,
    })
}

/// The glued rest of a short cluster, else the next token; `None` when both are
/// absent (the core's walk reports the missing value, and GNU died there).
fn next_or<'a>(args: &[&'a [u8]], idx: &mut usize, rest: &'a [u8]) -> Option<&'a [u8]> {
    if !rest.is_empty() {
        Some(rest)
    } else if *idx < args.len() {
        let v = args[*idx];
        *idx += 1;
        Some(v)
    } else {
        None
    }
}

/// The value of a required-value short option: the glued rest, else the token after
/// the cluster. `*idx` is the index of the cluster token; on return it points at the
/// last consumed token, so the loop's trailing `idx += 1` lands on the next one.
fn short_value<'a>(args: &[&'a [u8]], idx: &mut usize, rest: &'a [u8]) -> Option<&'a [u8]> {
    let mut k = *idx + 1;
    let v = next_or(args, &mut k, rest);
    *idx = k - 1;
    v
}

fn os(b: &[u8]) -> OsString {
    crate::platform::os_from_bytes(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    // `parse` reads only `c.args` (module note), so the tests give it the context the
    // dispatcher would: the arguments as the user typed them, and nothing else.
    fn p(args: &[&str]) -> Result<PrArgs, UsageError> {
        let ctx = ParseCtx {
            args: args.iter().map(OsString::from).collect(),
            ..Default::default()
        };
        parse(&clap::ArgMatches::default(), &ctx)
    }

    fn ok(args: &[&str]) -> PrArgs {
        p(args).unwrap_or_else(|e| panic!("parse {args:?}: {}", e.message))
    }

    fn err(args: &[&str]) -> UsageError {
        match p(args) {
            Err(e) => e,
            Ok(a) => panic!("parse {args:?} unexpectedly succeeded: {a:?}"),
        }
    }

    #[test]
    fn defaults_are_the_reference_ones() {
        let a = ok(&[]);
        assert_eq!(
            a.opts,
            Opts {
                first_page: 1,
                date_format: Some(b"%Y-%m-%d %H:%M".to_vec()),
                ..Opts::default()
            }
        );
        assert!(a.files.is_empty());
        assert_eq!(a.display, None);
    }

    #[test]
    fn the_help_text_lists_every_in_scope_option() {
        // G11: `--help` names every option the card is in scope for.
        let h = help_text();
        for opt in [
            "--pages",
            "--columns",
            "--across",
            "--show-control-chars",
            "--double-space",
            "--date-format",
            "--expand-tabs",
            "--form-feed",
            "--header",
            "--indent",
            "--join-lines",
            "--length",
            "--merge",
            "--number-lines",
            "--first-line-number",
            "--no-file-warnings",
            "--separator",
            "--sep-string",
            "--omit-header",
            "--omit-pagination",
            "--output-tabs",
            "--show-nonprinting",
            "--page-width",
            "-a",
            "-c",
            "-d",
            "-D",
            "-e",
            "-f",
            "-h",
            "-i",
            "-J",
            "-l",
            "-m",
            "-n",
            "-N",
            "-o",
            "-r",
            "-s",
            "-S",
            "-t",
            "-T",
            "-v",
            "-w",
            "-W",
        ] {
            assert!(h.contains(opt), "help lacks {opt}");
        }
    }

    #[test]
    fn version_text_names_gvnix_and_the_reference() {
        // the core's text (08 §2, api-0.137): the reference's version in GNU's shape
        assert!(
            version_text().starts_with("pr (gvnix, GNU coreutils compatible) 9.4\n"),
            "{}",
            version_text(),
        );
    }

    #[test]
    fn version_text_licenses_gpl() {
        // gvnix is GPL-3.0-or-later (the core's licence block)
        assert!(
            version_text().contains(
                "License GPLv3+: GNU GPL version 3 or later <https://gnu.org/licenses/gpl.html>."
            ),
            "{}",
            version_text(),
        );
    }

    #[test]
    fn help_text_is_gnu_coreutils_94s_verbatim() {
        // GNU's text (recorded from the reference image), not clap's generated table:
        // usage line, the `+FIRST_PAGE` row, and the translation-project line of the
        // reference's C locale. clap's rendering says `Arguments:` and wraps differently.
        let h = help_text();
        assert!(
            h.starts_with(
                "Usage: pr [OPTION]... [FILE]...\nPaginate or columnate FILE(s) for printing.\n"
            ),
            "{}",
            &h[..h.len().min(200)],
        );
        assert!(h.contains("  +FIRST_PAGE[:LAST_PAGE], --pages=FIRST_PAGE[:LAST_PAGE]\n"));
        assert!(
            h.contains("Report any translation bugs to <https://translationproject.org/team/>")
        );
        assert!(h.ends_with("or available locally via: info '(coreutils) pr invocation'\n"));
        assert!(
            !h.contains("Arguments:"),
            "help is clap's generated text, not GNU's"
        );
    }

    #[test]
    fn digit_options_accumulate_into_one_column_count() {
        assert_eq!(ok(&["-2"]).opts.columns, Some(2));
        assert_eq!(ok(&["-23"]).opts.columns, Some(23));
        assert_eq!(ok(&["-123"]).opts.columns, Some(123));
        assert_eq!(ok(&["-a", "-2", "-a"]).opts.columns, Some(2));
        assert!(
            ok(&["-t"]).opts.columns.is_none(),
            "no digits: the default 1"
        );
    }

    #[test]
    fn glued_optional_values_are_read_and_the_next_argument_is_not() {
        assert_eq!(ok(&["-n2"]).opts.chars_per_number, 2);
        assert_eq!(ok(&["-n"]).opts.chars_per_number, 5);
        assert_eq!(ok(&["-e8"]).opts.chars_per_input_tab, 8);
        assert_eq!(ok(&["-e"]).opts.chars_per_input_tab, 8);
        assert_eq!(ok(&["-et"]).opts.input_tab_char, b't');
        assert_eq!(
            ok(&["-sxy"]).opts.col_sep_string.as_deref(),
            Some(&b"xy"[..])
        );
        assert_eq!(
            ok(&["-S||"]).opts.col_sep_string.as_deref(),
            Some(&b"||"[..])
        );
        assert_eq!(ok(&["-i2"]).opts.chars_per_output_tab, 2);
        let a = ok(&["-n2", "file"]);
        assert_eq!(a.files.len(), 1, "-n never consumes the next argument");
    }

    #[test]
    fn required_values_come_from_the_next_argument() {
        let a = ok(&[
            "-w", "30", "-l", "10", "-o", "4", "-N", "7", "-D", "fmt", "-h", "H",
        ]);
        assert_eq!(a.opts.chars_per_line, 30);
        assert_eq!(a.opts.lines_per_page, 10);
        assert_eq!(a.opts.margin, 4);
        assert_eq!(a.opts.start_line_num, 7);
        assert_eq!(a.opts.date_format.as_deref(), Some(&b"fmt"[..]));
        assert_eq!(a.opts.custom_header.as_deref(), Some(&b"H"[..]));
        let a = ok(&["-W", "40"]);
        assert_eq!(a.opts.chars_per_line, 40);
        assert!(a.opts.truncate_lines);
        assert!(ok(&["-m"]).opts.merge);
    }

    #[test]
    fn long_options_with_equals_and_without() {
        let a = ok(&["--columns=3", "--pages=2:3"]);
        assert_eq!(a.opts.columns, Some(3));
        assert_eq!(a.opts.first_page, 2);
        assert_eq!(a.opts.last_page, 3);
        let a = ok(&["--columns", "3", "--pages", "2"]);
        assert_eq!(a.opts.columns, Some(3));
        assert_eq!(a.opts.first_page, 2);
        assert_eq!(a.opts.last_page, u64::MAX);
        assert!(ok(&["--across"]).opts.across);
        assert!(ok(&["--double-space"]).opts.double_space);
        assert_eq!(ok(&["--expand-tabs=4"]).opts.chars_per_input_tab, 4);
        assert!(ok(&["--form-feed"]).opts.form_feed);
        assert!(ok(&["--join-lines"]).opts.join_lines);
        assert!(ok(&["--merge"]).opts.merge);
        assert!(ok(&["--no-file-warnings"]).opts.ignore_failed_opens);
        assert!(!ok(&["--omit-header"]).opts.extremities);
        assert!(!ok(&["--omit-pagination"]).opts.extremities);
        assert_eq!(ok(&["--output-tabs=8"]).opts.chars_per_output_tab, 8);
        assert!(ok(&["--show-nonprinting"]).opts.show_nonprinting);
        assert!(ok(&["--show-control-chars"]).opts.show_control_chars);
    }

    #[test]
    fn display_options_stop_the_walk() {
        assert_eq!(ok(&["--help"]).display, Some(Display::Help));
        assert_eq!(ok(&["-t", "--help"]).display, Some(Display::Help));
        assert_eq!(ok(&["--version"]).display, Some(Display::Version));
    }

    #[test]
    fn double_dash_makes_the_rest_files() {
        let a = ok(&["-t", "--", "-2", "+3"]);
        assert!(a.opts.columns.is_none(), "-- shields the digits");
        assert_eq!(a.files.len(), 2);
    }

    #[test]
    fn old_style_page_specifications() {
        assert_eq!(ok(&["+2"]).opts.first_page, 2);
        assert_eq!(ok(&["+2:5"]).opts.first_page, 2);
        assert_eq!(ok(&["+2:5"]).opts.last_page, 5);
        assert_eq!(ok(&["+1"]).opts.first_page, 1);
        assert_eq!(err(&["+x"]).message, "invalid + argument 'x'");
    }

    #[test]
    fn the_old_short_option_triad_translates_after_the_loop() {
        // GNU's `-s` and `-w` are the old options: `-w` alone activates -J, and with a
        // column count it activates -W; `-s` with those annuls column alignment (src/pr.c).
        let a = ok(&["-w", "40"]);
        assert!(a.opts.old_w && a.opts.old_options);
        assert!(
            a.opts.join_lines,
            "old -w without a column count activates -J"
        );
        let a = ok(&["-2", "-w", "40"]);
        assert!(
            a.opts.truncate_lines,
            "old -w with a column count activates -W"
        );
        let a = ok(&["-2", "-w", "40", "-s", "x"]);
        assert!(a.opts.truncate_lines && a.opts.use_col_separator);
        let a = ok(&["-2", "-s", "x"]);
        assert!(a.opts.join_lines, "old -s with a column count activates -J");
    }

    #[test]
    fn merge_conflicts_are_gnu_fatal() {
        let e = err(&["-m", "-2"]);
        assert_eq!(
            e.message,
            "cannot specify number of columns when printing in parallel"
        );
        assert_eq!(e.code, Some(1));
        let e = err(&["-m", "-a"]);
        assert_eq!(
            e.message,
            "cannot specify both printing across and printing in parallel"
        );
        assert_eq!(e.code, Some(1));
    }

    #[test]
    fn an_empty_number_value_is_the_range_error() {
        // A missing value belongs to the core's getopt walk ("option requires an
        // argument"), but an empty glued value reaches getoptnum as "" and is refused
        // with GNU's range wording.
        let e = err(&["-w="]);
        assert!(e.message.contains("invalid number of characters"));
    }

    #[test]
    fn invalid_numbers_are_gnu_fatal_with_errno_wording() {
        let e = err(&["-w", "0"]);
        assert_eq!(
            e.message,
            "'-w PAGE_WIDTH' invalid number of characters: \u{2018}0\u{2019}: Numerical result out of range"
        );
        assert_eq!(e.code, Some(1));
        let e = err(&["-w", "99999999999999999999"]);
        assert!(e.message.contains("Value too large for defined data type"));
        let e = err(&["-l", "abc"]);
        assert_eq!(
            e.message,
            "'-l PAGE_LENGTH' invalid number of lines: \u{2018}abc\u{2019}"
        );
        let e = err(&["-o", "abc"]);
        assert_eq!(
            e.message,
            "'-o MARGIN' invalid line offset: \u{2018}abc\u{2019}"
        );
        let e = err(&["-N", "99999999999999999999"]);
        assert!(
            e.message
                .contains("'-N NUMBER' invalid starting line number")
        );
    }

    #[test]
    fn extra_characters_end_the_digit_run() {
        // `-2x`: the digit run stops at `x`; the core's getopt walk reports the unknown
        // option (its message is what `pr` prints — see tests/golden), and the scan
        // keeps the columns it accumulated.
        assert_eq!(ok(&["-2x"]).opts.columns, Some(2));
    }

    #[test]
    fn the_column_separator_defaults_are_gnu_ones() {
        let o = ok(&[]).opts;
        assert_eq!(o.number_separator, b'\t');
        assert_eq!(o.chars_per_output_tab, 8);
        assert_eq!(o.chars_per_number, 5);
        assert_eq!(o.lines_per_page, 66);
        assert_eq!(o.chars_per_line, 72);
        assert!(!o.truncate_lines);
        assert!(o.extremities);
    }
}
