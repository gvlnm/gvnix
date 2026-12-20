//! `locate`'s options, read the way plocate reads them (`plocate-1.1.19/plocate.cpp:835-975`):
//! `getopt_long` with the optstring `"Abcd:ehil:n:N0rwVD"` and the long table in plocate's
//! order, then the patterns left after the loop.
//!
//! Clap only carries the raw words (04 §8: none of plocate's long names collide with the
//! core's reserved options); the words are replayed from `ParseCtx::args`, because the
//! answers glibc gives to `--reg x`, `--data=/w`, `-d/w`, `-bc`, `-` and `--` are the ones
//! the spec card asks for and clap has different ones of its own. plocate stops at
//! `-h`/`-V` right where they stand, so this loop does the same, and it leaves at the first
//! bad option (`default: exit(1)`), so nothing here chains several errors.
//!
//! The words are handled as bytes, as glibc handles `argv` as bytes: a `-d` naming a path
//! with a byte that is not UTF-8 reaches the database list unchanged.

use std::ffi::OsString;

use gvnix_applet_api::prelude::*;

/// What was asked for, in plocate's `main` shape.
#[derive(Clone, Debug)]
pub struct LocateArgs {
    /// The name the applet was invoked as: plocate prefixes some messages with it.
    pub prog: String,
    /// The patterns, in command-line order: every one of them must match (§2).
    pub patterns: Vec<Vec<u8>>,
    /// `-d`/`--database`, split as plocate's `parse_dbpaths` splits it, in the order the
    /// options came. Empty means §1's gvnix default: this week's database.
    pub dbpaths: Vec<Vec<u8>>,
    /// `match_basename`.
    pub basename: bool,
    /// `only_count`.
    pub count: bool,
    /// `ignore_case`.
    pub ignore_case: bool,
    /// `limit_matches`: `None` is plocate's unlimited; always > 0 (§2).
    pub limit: Option<u64>,
    /// `print_nul`.
    pub print_nul: bool,
    /// `literal_printing`.
    pub literal: bool,
    /// `patterns_are_regex` and `use_extended_regex`.
    pub regex: Regex,
    /// `check_existence` (`-e`, which plocate accepts but does not document).
    pub existing: bool,
    /// `-h`/`-V`, which print and leave there and there only.
    pub display: Option<Display>,
    /// Whether the text this run renders lands on a terminal (§7.3's quoting).
    pub stdout_tty: bool,
}

/// `-r`/`--regex`: which POSIX dialect the patterns are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Regex {
    None,
    Basic,
    Extended,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

impl Default for LocateArgs {
    fn default() -> Self {
        LocateArgs {
            prog: "locate".into(),
            patterns: Vec::new(),
            dbpaths: Vec::new(),
            basename: false,
            count: false,
            ignore_case: false,
            limit: None,
            print_nul: false,
            literal: false,
            regex: Regex::None,
            existing: false,
            display: None,
            stdout_tty: false,
        }
    }
}

/// The `val` glibc returns for `--regex`, which has no letter of its own (`EXTENDED_REGEX`).
const EXTENDED_REGEX: u8 = 1;
/// …nor for `--flush-cache` (`FLUSH_CACHE`).
const FLUSH_CACHE: u8 = 2;
/// …nor for `--ignore-spaces` (`IGNORE_SPACES`): plocate has it (undocumented, and it
/// refuses `--ignore-spaces -r p` with `ignore-spaces is not supported when using regexp`),
/// gvnix has no matching behaviour to give yet.
const IGNORE_SPACES: u8 = 3;

/// plocate's `long_options` (`plocate.cpp:838-855`) in its order, because glibc lists the
/// possibilities of an ambiguous abbreviation in that order.
const LONG: &[(&str, u8, bool)] = &[
    ("help", b'h', false),
    ("count", b'c', false),
    ("all", b'A', false),
    ("basename", b'b', false),
    ("database", b'd', true),
    ("existing", b'e', false),
    ("ignore-case", b'i', false),
    ("ignore-spaces", IGNORE_SPACES, false),
    ("limit", b'l', true),
    ("literal", b'N', false),
    ("null", b'0', false),
    ("version", b'V', false),
    ("regexp", b'r', false),
    ("regex", EXTENDED_REGEX, false),
    ("wholename", b'w', false),
    ("debug", b'D', false),
    ("flush-cache", FLUSH_CACHE, false),
];

/// plocate's optstring, verbatim (`plocate.cpp:861`).
const SHORT: &[u8] = b"Abcd:ehil:n:N0rwVD";

/// Accepts everything glibc accepts; `parse` decides what any of it means.
pub fn command() -> clap::Command {
    clap::Command::new("locate")
        .about("Find paths in the database `updatedb` built.")
        .override_usage("locate [OPTION]... PATTERN...")
        .infer_long_args(true)
        .disable_help_flag(true)
        .disable_version_flag(true)
        .version(crate::Locate::META.version)
        .after_help(HELP_OPTIONS)
        .arg(
            Arg::new("words")
                .num_args(0..)
                .allow_hyphen_values(true)
                .trailing_var_arg(true)
                .value_parser(value_parser!(OsString)),
        )
}

/// §2's option list for `locate --describe`, in plocate's own wording (`usage()`,
/// `plocate.cpp:802-817`). plocate documents no `-A`, `-D`, `-n`, `-e` or `--flush-cache`,
/// so none is listed here either.
const HELP_OPTIONS: &str = r#"  -b, --basename         search only the file name portion of path names
  -c, --count            print number of matches instead of the matches
  -d, --database DBPATH  search for files in DBPATH
                         (default is the newest weekly database that
                         `gvnix updatedb` wrote in your gvnix place)
  -i, --ignore-case      search case-insensitively
  -l, --limit LIMIT      stop after LIMIT matches
  -0, --null             delimit matches by NUL instead of newline
  -N, --literal          do not quote filenames, even if printing to a tty
  -r, --regexp           interpret patterns as basic regexps (slow)
      --regex            interpret patterns as extended regexps (slow)
  -w, --wholename        search the entire path name (default; see -b)
      --help             print this help
      --version          print version information

gvnix: -e/--existing and -n (plocate's second spelling of -l) are accepted too.
gvnix: the database is gvnix's, so --sql, --select, --emit and routing work on the
      gvnix.locate@1 fields of the rows it holds.
"#;

/// §2's option loop, then §2's pattern list.
pub fn parse(_m: &clap::ArgMatches, c: &ParseCtx) -> Result<LocateArgs, UsageError> {
    let prog = c.prog.clone();
    let mut a = LocateArgs {
        prog: c.prog.clone(),
        stdout_tty: c.stdout_tty,
        ..Default::default()
    };
    let mut words = c.args.iter();
    let mut operands: Vec<Vec<u8>> = Vec::new();
    let mut only_operands = false;

    while let Some(arg) = words.next() {
        if a.display.is_some() {
            // `-h` and `-V` print and `exit(EXIT_SUCCESS)` where they stand.
            break;
        }
        let b = arg.as_encoded_bytes();
        if only_operands || b.is_empty() || b == b"-" || b[0] != b'-' {
            // glibc permutes a lone `-` and anything without a dash to the operand list.
            operands.push(b.to_vec());
            continue;
        }
        if b == b"--" {
            only_operands = true;
            continue;
        }
        if let Some(body) = b.strip_prefix(b"--") {
            let (name, inline) = match body.iter().position(|&x| x == b'=') {
                Some(i) => (body[..i].to_vec(), Some(body[i + 1..].to_vec())),
                None => (body.to_vec(), None),
            };
            // glibc: an exact name wins over any number of prefix matches.
            let exact = LONG
                .iter()
                .find(|(n, _, _)| n.as_bytes() == name.as_slice());
            let hits: Vec<(&str, u8, bool)> = LONG
                .iter()
                .filter(|(n, _, _)| n.as_bytes().starts_with(name.as_slice()))
                .copied()
                .collect();
            let hit = exact.copied().or_else(|| hits.first().copied());
            let (lname, letter, valued) = match (hit, hits.len()) {
                (Some(h), _) if exact.is_some() || h.0.as_bytes() == name.as_slice() => h,
                (Some(h), 1) => h,
                (Some(_), _) => {
                    let shown = shown(&name, inline.as_deref(), b);
                    return Err(raw(format!(
                        "{prog}: option '{shown}' is ambiguous; possibilities:{}\n",
                        ambiguous(&name)
                    )));
                }
                (None, _) => {
                    let shown = shown(&name, inline.as_deref(), b);
                    return Err(raw(format!("{prog}: unrecognized option '{shown}'\n")));
                }
            };
            let value = match (inline, valued) {
                (Some(v), true) => Some(v),
                (Some(_), false) => {
                    return Err(raw(format!(
                        "{prog}: option '--{lname}' doesn't allow an argument\n"
                    )));
                }
                (None, false) => None,
                (None, true) => match words.next() {
                    Some(v) => Some(v.as_encoded_bytes().to_vec()),
                    None => {
                        return Err(raw(format!(
                            "{prog}: option '--{lname}' requires an argument\n"
                        )));
                    }
                },
            };
            if let Control::Stop = dispatch(&prog, letter, value, &mut a)? {
                break;
            }
            continue;
        }

        // A short option, or a cluster of them: glibc works through the cluster letter by
        // letter, and the first one that takes a value takes the rest of the word.
        let mut i = 1usize;
        while i < b.len() {
            let letter = b[i];
            i += 1;
            let Some(k) = SHORT.iter().position(|&c| c == letter) else {
                return Err(raw(format!(
                    "{prog}: invalid option -- '{}'\n",
                    char_of(letter)
                )));
            };
            let valued = SHORT.get(k + 1) == Some(&b':');
            let value = if !valued {
                None
            } else if i < b.len() {
                let rest = b[i..].to_vec();
                i = b.len();
                Some(rest)
            } else {
                match words.next() {
                    Some(v) => Some(v.as_encoded_bytes().to_vec()),
                    None => {
                        return Err(raw(format!(
                            "{prog}: option requires an argument -- '{}'\n",
                            char_of(letter)
                        )));
                    }
                }
            };
            if let Control::Stop = dispatch(&prog, letter, value, &mut a)? {
                break;
            }
        }
    }

    // §7.1: no pattern is an error, unless `-h`/`-V` already left.
    if a.display.is_none() && operands.is_empty() {
        return Err(raw(format!("{prog}: no pattern to search for specified\n")));
    }
    a.patterns = operands;
    Ok(a)
}

/// glibc's `possibilities:` list: every long option the abbreviation could mean, in the
/// table's order, each in its own quotes.
fn ambiguous(prefix: &[u8]) -> String {
    LONG.iter()
        .filter(|(n, _, _)| n.as_bytes().starts_with(prefix))
        .map(|(n, _, _)| format!(" '--{n}'"))
        .collect()
}

/// The option name glibc echoes in its message: the whole word for `--x=v`, the name with
/// its two dashes for `--x v` (card §7.2: `locate: option '--reg' is ambiguous`).
fn shown(name: &[u8], inline: Option<&[u8]>, whole: &[u8]) -> String {
    match inline {
        Some(_) => String::from_utf8_lossy(whole).into_owned(), // lint: allow(lossy) in a message
        None => format!("--{}", String::from_utf8_lossy(name)), // lint: allow(lossy) in a message
    }
}

/// A byte as glibc's `%c` prints it.
fn char_of(b: u8) -> char {
    b as char
}

enum Control {
    Continue,
    Stop,
}

/// plocate's `switch (c)` (`plocate.cpp:866-921`), one option of either spelling.
fn dispatch(
    prog: &str,
    val: u8,
    value: Option<Vec<u8>>,
    a: &mut LocateArgs,
) -> Result<Control, UsageError> {
    match val {
        // `-A`/`--all`: plocate reads it and ignores it (measured: `locate -A src main` is
        // `locate src main`), so there is nothing to do here either.
        b'A' => Ok(Control::Continue),
        b'b' => {
            a.basename = true;
            Ok(Control::Continue)
        }
        b'c' => {
            a.count = true;
            Ok(Control::Continue)
        }
        b'd' => {
            parse_dbpaths(&value.unwrap_or_default(), &mut a.dbpaths)?;
            Ok(Control::Continue)
        }
        b'e' => {
            a.existing = true;
            Ok(Control::Continue)
        }
        b'h' => {
            a.display = Some(Display::Help);
            Ok(Control::Stop)
        }
        b'i' => {
            a.ignore_case = true;
            Ok(Control::Continue)
        }
        // `-n` is plocate's second spelling of `-l` (the same `case` in its switch).
        b'l' | b'n' => {
            let n = atoll(&value.unwrap_or_default());
            if n <= 0 {
                return Err(raw(
                    "Error: limit must be a strictly positive number.\n".to_string()
                ));
            }
            a.limit = Some(n as u64);
            Ok(Control::Continue)
        }
        b'N' => {
            a.literal = true;
            Ok(Control::Continue)
        }
        b'0' => {
            a.print_nul = true;
            Ok(Control::Continue)
        }
        b'r' => {
            a.regex = Regex::Basic;
            Ok(Control::Continue)
        }
        EXTENDED_REGEX => {
            a.regex = Regex::Extended;
            Ok(Control::Continue)
        }
        b'w' => {
            a.basename = false;
            Ok(Control::Continue)
        }
        b'V' => {
            a.display = Some(Display::Version);
            Ok(Control::Stop)
        }
        // §3: out of the pilot's scope, refused rather than half-implemented.
        b'D' => Err(UsageError::unsupported("-D")),
        FLUSH_CACHE => Err(UsageError::unsupported("--flush-cache")),
        IGNORE_SPACES => Err(UsageError::unsupported("--ignore-spaces")),
        other => Err(raw(format!(
            "{prog}: invalid option -- '{}'\n",
            char_of(other)
        ))),
    }
}

/// plocate's `parse_dbpaths` (`plocate.cpp:760-800`): `:` separates, `\` quotes the next
/// character, and a `\` at the very end is an error of its own. `run.rs` splits
/// `LOCATE_PATH` with it too (`pub(crate)` for that one caller outside `args`).
pub(crate) fn parse_dbpaths(s: &[u8], output: &mut Vec<Vec<u8>>) -> Result<(), UsageError> {
    let mut str = Vec::new();
    let mut ptr = 0usize;
    while ptr < s.len() {
        if s[ptr] == b'\\' {
            if ptr + 1 >= s.len() {
                return Err(raw(
                    "ERROR: Escape character at the end of string\n".to_string()
                ));
            }
            str.push(s[ptr + 1]);
            ptr += 2;
            continue;
        }
        if s[ptr] == b':' {
            output.push(std::mem::take(&mut str));
            ptr += 1;
            continue;
        }
        str.push(s[ptr]);
        ptr += 1;
    }
    output.push(str);
    Ok(())
}

/// glibc's `atoll`: a sign, digits, and it stops at anything else; the value saturates
/// rather than overflowing, which is what keeps `-l 99999999999999999999` a limit and not
/// an allocation (08 §2: nothing here allocates in proportion to a number).
fn atoll(s: &[u8]) -> i64 {
    let mut i = 0;
    while s.get(i) == Some(&b' ') || s.get(i) == Some(&b'\t') {
        i += 1;
    }
    let neg = match s.get(i) {
        Some(b'-') => {
            i += 1;
            true
        }
        Some(b'+') => {
            i += 1;
            false
        }
        _ => false,
    };
    let mut n: i64 = 0;
    for &b in &s[i..] {
        if !b.is_ascii_digit() {
            break;
        }
        let d = i64::from(b - b'0');
        n = match n.checked_mul(10) {
            Some(x) => match x.checked_add(d) {
                Some(x) => x,
                None => return if neg { i64::MIN } else { i64::MAX },
            },
            None => return if neg { i64::MIN } else { i64::MAX },
        };
    }
    if neg { -n } else { n }
}

/// A message plocate prints as it is, with status 1 (§7.1).
fn raw(text: String) -> UsageError {
    UsageError::raw(text, 1)
}

/// plocate's `usage()` (`plocate.cpp:802-817`), with gvnix's default database where plocate
/// names `/var/lib/plocate/plocate.db`.
pub fn help_text() -> String {
    format!("Usage: locate [OPTION]... PATTERN...\n\n{HELP_OPTIONS}")
}

/// plocate's `-V` is `plocate 1.1.19` and the copyright block; gvnix names itself and its
/// reference, as `updatedb` and `ps` do, and says which plocate it matches.
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Locate as gvnix_applet_api::AppletImpl>::META)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args_of(argv: &[&str]) -> Result<LocateArgs, UsageError> {
        let c = ParseCtx {
            prog: "locate".into(),
            args: argv.iter().map(OsString::from).collect(),
            ..ParseCtx::default()
        };
        let m = command()
            .try_get_matches_from(c.args.clone())
            .expect("clap accepts anything here");
        parse(&m, &c)
    }

    fn err(argv: &[&str]) -> String {
        let e = args_of(argv).expect_err("a refusal");
        assert_eq!(e.code, Some(1), "{argv:?}: plocate exits 1");
        assert!(!e.hint, "{argv:?}: plocate prints no Try line");
        e.message
    }

    #[test]
    fn patterns_are_operands_in_order() {
        let a = args_of(&["src", "main"]).unwrap();
        assert_eq!(a.patterns, vec![b"src".to_vec(), b"main".to_vec()]);
    }

    #[test]
    fn options_permute_around_patterns() {
        let a = args_of(&["src", "-b", "main"]).unwrap();
        assert!(a.basename);
        assert_eq!(a.patterns, vec![b"src".to_vec(), b"main".to_vec()]);
    }

    #[test]
    fn clusters_and_attached_values() {
        let a = args_of(&["-0ci", "src"]).unwrap();
        assert!(a.print_nul && a.count && a.ignore_case);
        let a = args_of(&["-d/work/t.db", "-l2", "x"]).unwrap();
        assert_eq!(a.dbpaths, vec![b"/work/t.db".to_vec()]);
        assert_eq!(a.limit, Some(2));
    }

    #[test]
    fn long_forms_and_abbreviations() {
        let a = args_of(&["--ignore-case", "--lim=3", "x"]).unwrap();
        assert!(a.ignore_case);
        assert_eq!(a.limit, Some(3));
        let a = args_of(&["--data=/w/t.db", "x"]).unwrap();
        assert_eq!(a.dbpaths, vec![b"/w/t.db".to_vec()]);
        // `--regex` is a prefix of `--regexp`, and still the option it means (glibc).
        assert_eq!(args_of(&["--regex", "x"]).unwrap().regex, Regex::Extended);
        assert_eq!(
            err(&["--reg", "x"]),
            "locate: option '--reg' is ambiguous; possibilities: '--regexp' '--regex'\n"
        );
        assert_eq!(
            err(&["--statistics"]),
            "locate: unrecognized option '--statistics'\n"
        );
        // `--i` and `--ignore` are ambiguous in plocate too (release sweep 324: measured
        // `locate --i x` → possibilities '--ignore-case' '--ignore-spaces', exit 1).
        assert_eq!(
            err(&["--i", "x"]),
            "locate: option '--i' is ambiguous; possibilities: '--ignore-case' '--ignore-spaces'\n"
        );
        assert_eq!(
            err(&["--ignore", "x"]),
            "locate: option '--ignore' is ambiguous; possibilities: '--ignore-case' '--ignore-spaces'\n"
        );
        assert_eq!(err(&["-Z"]), "locate: invalid option -- 'Z'\n");
        assert_eq!(
            err(&["--statistics=x"]),
            "locate: unrecognized option '--statistics=x'\n"
        );
    }

    #[test]
    fn missing_option_arguments_are_glibc_s() {
        assert_eq!(err(&["-d"]), "locate: option requires an argument -- 'd'\n");
        assert_eq!(
            err(&["--database"]),
            "locate: option '--database' requires an argument\n"
        );
        assert_eq!(
            err(&["--limit"]),
            "locate: option '--limit' requires an argument\n"
        );
        assert_eq!(err(&["-l"]), "locate: option requires an argument -- 'l'\n");
    }

    #[test]
    fn basename_and_wholename_last_wins() {
        assert!(args_of(&["-b", "x"]).unwrap().basename);
        assert!(!args_of(&["-b", "-w", "x"]).unwrap().basename);
        assert!(args_of(&["-w", "-b", "x"]).unwrap().basename);
    }

    #[test]
    fn regex_dialects() {
        assert_eq!(args_of(&["-r", "x"]).unwrap().regex, Regex::Basic);
        assert_eq!(args_of(&["--regex", "x"]).unwrap().regex, Regex::Extended);
        assert_eq!(args_of(&["x"]).unwrap().regex, Regex::None);
    }

    #[test]
    fn limit_is_strictly_positive() {
        let m = "Error: limit must be a strictly positive number.\n";
        assert_eq!(err(&["-l", "0", "x"]), m);
        assert_eq!(err(&["-l", "x", "x"]), m);
        assert_eq!(err(&["-l", "-3", "x"]), m);
        assert_eq!(err(&["--limit", "", "x"]), m);
        assert_eq!(args_of(&["-l", "1k", "x"]).unwrap().limit, Some(1));
        assert_eq!(args_of(&["-l", " 7", "x"]).unwrap().limit, Some(7));
        assert_eq!(
            args_of(&["-l", "99999999999999999999", "x"]).unwrap().limit,
            Some(i64::MAX as u64)
        );
        assert_eq!(args_of(&["-n", "2", "x"]).unwrap().limit, Some(2));
        // `0x10` is `0` to `atoll`, and 0 is the number plocate refuses (card §7.1, which
        // the §2 note about "0 means unlimited" contradicts; the measured line governs).
        assert_eq!(err(&["-l", "0x10", "x"]), m);
    }

    #[test]
    fn no_pattern_is_plocate_s_message() {
        assert_eq!(err(&[]), "locate: no pattern to search for specified\n");
        assert_eq!(
            err(&["-d", "/x.db"]),
            "locate: no pattern to search for specified\n"
        );
    }

    #[test]
    fn database_lists_split_on_colons() {
        let a = args_of(&["-d", "/a.db:/b.db", "x"]).unwrap();
        assert_eq!(a.dbpaths, vec![b"/a.db".to_vec(), b"/b.db".to_vec()]);
        let a = args_of(&["-d", "/a.db:/b.db", "-d", "/c.db", "x"]).unwrap();
        assert_eq!(
            a.dbpaths,
            vec![b"/a.db".to_vec(), b"/b.db".to_vec(), b"/c.db".to_vec()]
        );
        let a = args_of(&["-d", r"/a\:b.db", "x"]).unwrap();
        assert_eq!(a.dbpaths, vec![b"/a:b.db".to_vec()]);
        assert_eq!(
            err(&["-d", r"/a.db\", "x"]),
            "ERROR: Escape character at the end of string\n"
        );
        let a = args_of(&["-d", "/é.db", "x"]).unwrap();
        assert_eq!(a.dbpaths, vec!["/é.db".as_bytes().to_vec()]);
    }

    #[test]
    fn double_dash_ends_the_options() {
        let a = args_of(&["--", "-weird"]).unwrap();
        assert_eq!(a.patterns, vec![b"-weird".to_vec()]);
    }

    #[test]
    fn help_and_version_stop_the_loop() {
        let a = args_of(&["-h"]).unwrap();
        assert_eq!(a.display, Some(Display::Help));
        let a = args_of(&["-V", "-Z"]).unwrap();
        assert_eq!(a.display, Some(Display::Version));
        assert!(help_text().starts_with("Usage: locate [OPTION]... PATTERN...\n"));
        assert!(version_text().starts_with("locate 1.1.19 (gvnix, plocate compatible)\n"));
    }

    /// The block is plocate's, and plocate indents every option line by two. A `\`
    /// continuation at the end of a string literal's opening line swallows the indentation of
    /// what follows it, which is how this first lost its `-b` row.
    #[test]
    fn every_option_line_is_indented() {
        for line in help_text().lines().skip(2).take_while(|l| !l.is_empty()) {
            assert!(line.starts_with("  "), "{line:?} lost its indent");
        }
        assert_eq!(
            help_text().lines().nth(2),
            Some("  -b, --basename         search only the file name portion of path names")
        );
    }

    #[test]
    fn hidden_and_unsupported_options() {
        assert!(
            args_of(&["-A", "-c", "x"]).unwrap().count,
            "-A is ignored, as by plocate"
        );
        assert!(args_of(&["-e", "x"]).unwrap().existing);
        assert_eq!(
            args_of(&["-D", "x"]).unwrap_err().message,
            "option '-D' is not supported by gvnix yet"
        );
        assert_eq!(
            args_of(&["--flush-cache", "x"]).unwrap_err().message,
            "option '--flush-cache' is not supported by gvnix yet"
        );
        assert_eq!(
            args_of(&["--ignore-spaces", "x"]).unwrap_err().message,
            "option '--ignore-spaces' is not supported by gvnix yet"
        );
    }

    #[test]
    fn a_lone_dash_and_an_empty_word_are_patterns() {
        let a = args_of(&["-", ""]).unwrap();
        assert_eq!(a.patterns, vec![b"-".to_vec(), b"".to_vec()]);
    }

    #[test]
    fn a_pattern_that_looks_like_an_option_is_still_an_option() {
        // plocate's `main` never treats a word as a pattern just because it looks odd:
        // `-work` is `-w` then `-o`, and `-o` is not plocate's option.
        assert_eq!(err(&["-work"]), "locate: invalid option -- 'o'\n");
    }

    #[test]
    fn atoll_stops_at_the_first_non_digit() {
        assert_eq!(atoll(b""), 0);
        assert_eq!(atoll(b"7"), 7);
        assert_eq!(atoll(b"-7"), -7);
        assert_eq!(atoll(b"+7x"), 7);
        assert_eq!(atoll(b"9223372036854775808"), i64::MAX);
        assert_eq!(atoll(b"-9223372036854775809"), i64::MIN);
    }

    #[test]
    fn a_long_option_that_is_a_prefix_of_another_is_not_ambiguous() {
        assert!(
            args_of(&["--n", "x"]).unwrap().print_nul,
            "--null is NUL separators, not the literal name of -N"
        );
        assert!(args_of(&["--lit", "x"]).unwrap().literal, "--literal");
        assert!(args_of(&["--vers", "x"]).unwrap().display == Some(Display::Version));
        assert_eq!(
            args_of(&["--lim", "4", "x"]).unwrap().limit,
            Some(4),
            "--limit, unambiguous"
        );
    }
}
