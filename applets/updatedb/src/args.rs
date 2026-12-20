//! `updatedb`'s options, read the way plocate reads them (`plocate-1.1.19/conf.cpp:389-575`,
//! `622-638`): `getopt_long` with the optstring `"U:Ve:f:hl:n:o:vb:D"` and the long table in
//! plocate's order, then `/etc/updatedb.conf` merged in under them, then the operands
//! refused.
//!
//! Clap is only there to accept what glibc accepts; the values are replayed from
//! `ParseCtx::args` (the pattern of `applets/ps/src/args.rs:196-300`), because the answers
//! glibc gives to `--prune x`, `--data=/w`, `-o=x` and `-` are the ones §2 asks for and
//! clap has different ones of its own. plocate stops at `-h`/`-V` right where they stand,
//! which is 04 §2's glibc order, so this loop does the same.

use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

use gvnix_applet_api::prelude::*;

/// What was asked for, in plocate's `conf_*` shape.
#[derive(Clone, Debug)]
pub struct UpdatedbArgs {
    /// The name the applet was invoked as, for the messages plocate prefixes with it.
    pub prog: String,
    /// The command line as §2's `meta.command` records it.
    pub command: String,
    /// The user's gvnix place, from the stage's environment: what `--keep` and `--plain`
    /// have a list of, and what §5's write pattern names.
    pub home_place: Option<PathBuf>,
    /// `conf_scan_root`: the `-U` argument as given, `/` without one. Run time resolves it
    /// the way plocate's `realpath` does (`conf.cpp:486-494`).
    pub root: OsString,
    /// `conf_output`: as given, or `None` for §2's gvnix default (this week's file in the
    /// invoking user's place). plocate's own default is `/var/lib/plocate/plocate.db`.
    pub output: Option<OsString>,
    /// `conf_verbose`.
    pub verbose: bool,
    /// `conf_prunenames`, `conf_prunepaths`, `conf_prunefs` as the *command line* left
    /// them; `replaced_*` says whether a replacing form dropped the config file's list
    /// (`conf.cpp:441-460`), which is what §2's `-n`/`-e`/`-f` versus
    /// `--prunenames`/`--prunepaths`/`--prunefs` distinction is.
    pub prune_names: Vec<String>,
    pub prune_paths: Vec<String>,
    pub prune_fs: Vec<String>,
    pub replaced_names: bool,
    pub replaced_paths: bool,
    pub replaced_fs: bool,
    /// `conf_prune_bind_mounts`: plocate's own default is false (`conf.cpp:34`); the image's
    /// `/etc/updatedb.conf` says yes, which is §2's pitfall.
    pub prune_bind_mounts: Option<bool>,
    /// `-l`/`--require-visibility`: accepted, checked, and unused (§2). `None` is plocate's
    /// default, yes.
    pub require_visibility: Option<bool>,
    /// `-b`/`--block-size`: accepted, unchecked (plocate `atoi`s it) and unused: the file is
    /// the core's sqlite snapshot, which optimises itself, as plocate's own help says.
    pub block_size: Option<String>,
    /// `--keep N` (§2, gvnix): the weekly databases left in the place.
    pub keep: usize,
    /// `--plain N` (§2, gvnix): of the kept weeks, the newest N that stay plain sqlite.
    pub plain: usize,
    /// `-h`/`-V`, which end the loop there and there only.
    pub display: Option<Display>,
}

/// plocate's `-h` and `-V`, whose texts §2 keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// §2: four weekly databases, which is a month of cron jobs.
pub const DEFAULT_KEEP: usize = 4;

/// §2: of those, the two newest weeks stay plain sqlite; older kept weeks are compressed.
pub const DEFAULT_PLAIN: usize = 2;

impl Default for UpdatedbArgs {
    fn default() -> Self {
        UpdatedbArgs {
            prog: "updatedb".into(),
            command: "updatedb".into(),
            home_place: None,
            root: OsString::from("/"),
            output: None,
            verbose: false,
            prune_names: Vec::new(),
            prune_paths: Vec::new(),
            prune_fs: Vec::new(),
            replaced_names: false,
            replaced_paths: false,
            replaced_fs: false,
            prune_bind_mounts: None,
            require_visibility: None,
            block_size: None,
            keep: DEFAULT_KEEP,
            plain: DEFAULT_PLAIN,
            display: None,
        }
    }
}

impl UpdatedbArgs {
    /// Whether `--keep` and `--plain` have anything to act on (§5's `updatedb.prune`).
    pub fn weekly_output(&self) -> bool {
        self.output.is_none()
    }
}

/// plocate's `long_options` (`conf.cpp:389-408`) in its order, because glibc lists the
/// possibilities of an ambiguous abbreviation in that order. `None` for the letter is one
/// of the two entries whose `val` is not a character, which is why `-B`, `-F`, `-N` and
/// `-P` are long-only (§2's "-V is not --version's abbreviation" note is the other half of
/// the same fact: the optstring decides which letters are short options).
const LONG: &[(&str, Option<char>, bool)] = &[
    ("add-prunefs", Some('f'), true),
    ("add-prunenames", Some('n'), true),
    ("add-prunepaths", Some('e'), true),
    ("add-single-prunepath", None, true),
    ("database-root", Some('U'), true),
    ("debug-pruning", None, false),
    ("help", Some('h'), false),
    ("output", Some('o'), true),
    ("prune-bind-mounts", Some('B'), true),
    ("prunefs", Some('F'), true),
    ("prunenames", Some('N'), true),
    ("prunepaths", Some('P'), true),
    ("require-visibility", Some('l'), true),
    ("verbose", Some('v'), false),
    ("version", Some('V'), false),
    ("block-size", Some('b'), true),
    ("debug", Some('D'), false),
];

/// plocate's optstring, verbatim (`conf.cpp:421`).
const SHORT: &str = "U:Ve:f:hl:n:o:vb:D";

/// The two options §2 adds for the weekly layout.
const GVNIX_LONG: &[(&str, bool)] = &[("keep", true), ("plain", true)];

/// The letters `--add-single-prunepath` and `--debug-pruning` stand for; plocate gives
/// them `enum` values of their own, and `-B`/`-F`/`-N`/`-P` are their long forms' letters.
const SINGLE_PATH: char = '\u{1}';
const DEBUG_PRUNING: char = '\u{2}';

/// Accepts everything glibc accepts; `parse` decides what any of it means.
pub fn command() -> clap::Command {
    clap::Command::new("updatedb")
        .about("Build a locate database: walk a tree and store every path with its stat.")
        .override_usage("updatedb [OPTION]...")
        // §2's option loop is glibc's own, taken apart in `parse`; clap only carries the
        // raw words here, so the long-args shape is declared for 04 §8 and never matched.
        .infer_long_args(true)
        .disable_help_flag(true)
        .disable_version_flag(true)
        .version(crate::Updatedb::META.version)
        .after_help(HELP_OPTIONS)
        .arg(
            Arg::new("words")
                .num_args(0..)
                .allow_hyphen_values(true)
                .trailing_var_arg(true)
                .value_parser(value_parser!(OsString)),
        )
}

/// §2's option list for `updatedb --describe`, in plocate's own wording (its `help()`).
/// `--prune-bind-mounts`, `--prunefs`, `--prunenames` and `--prunepaths` have no short
/// form: plocate's `getopt` optstring (`conf.cpp:423`) is `U:Ve:f:hl:n:o:vb:D`, so `-B`,
/// `-F`, `-N` and `-P` are `invalid option` there and here (measured; `-B` only reaches
/// plocate as a long option's `val`).
const HELP_OPTIONS: &str = "\
  -U, --database-root PATH       the subtree to store in database (default \"/\")
  -o, --output FILE              database to update (default: this week's file
                                 in your gvnix place)
  -v, --verbose                  print paths of files as they are found
  -h, --help                     print this help
  -V, --version                  print version information
  -e, --add-prunepaths PATHS     omit also PATHS (space-separated)
  -n, --add-prunenames NAMES     omit also NAMES (space-separated)
  -f, --add-prunefs FS           omit also FS (space-separated)
      --add-single-prunepath PATH  omit also PATH
      --prunepaths PATHS         paths to omit from database
      --prunenames NAMES         directory names to omit from database
      --prunefs FS               filesystems to omit from database
      --prune-bind-mounts FLAG   omit bind mounts (default \"no\")
  -l, --require-visibility FLAG  accepted, no effect (a gvnix database holds only
                                 what its writer could read)
  -b, --block-size SIZE          accepted, no effect (plocate's index detail)
      --keep N                   weekly databases to keep (gvnix, default 4)
      --plain N                  of those, the newest N that stay plain
                                 (gvnix, default 2)
";

/// `conf_prepare`'s loop.
pub fn parse(_m: &clap::ArgMatches, c: &ParseCtx) -> Result<UpdatedbArgs, UsageError> {
    // plocate prints its program name as `updatedb`; `exec -a` and the core's `prog` are
    // the same word here.
    let prog = c.prog.clone();
    let mut a = UpdatedbArgs::default();
    // plocate's "the command line has already set this" flags (`conf.cpp:410-417`).
    let mut got = Got::default();
    let mut words = c.args.iter().peekable();
    let mut operands = 0usize;
    let mut only_operands = false;

    while let Some(arg) = words.next() {
        let w = arg.to_string_lossy().into_owned(); // lint: allow(lossy) only its shape
        if a.display.is_some() {
            // `-h` and `-V` print and `exit(EXIT_SUCCESS)` where they stand.
            break;
        }
        if only_operands || w.is_empty() || w == "-" || !w.starts_with('-') {
            // glibc permutes a lone `-` and anything without a dash to the operand list.
            operands += 1;
            continue;
        }
        if w == "--" {
            only_operands = true;
            continue;
        }
        if let Some(body) = w.strip_prefix("--") {
            let (name, inline) = match body.split_once('=') {
                Some((n, v)) => (n.to_string(), Some(v.to_string())),
                None => (body.to_string(), None),
            };
            let mut hits = LONG
                .iter()
                .filter(|(n, _, _)| n.starts_with(name.as_str()))
                .map(|(n, l, v)| (*n, *l, *v, None))
                .chain(
                    GVNIX_LONG
                        .iter()
                        .filter(|(n, _)| n.starts_with(name.as_str()))
                        .map(|(n, v)| (*n, None, *v, Some(*n))),
                );
            let first = hits.next();
            let second = hits.next();
            let shown = match &inline {
                Some(_) => w.clone(),
                None => format!("--{name}"),
            };
            let (lname, letter, valued, gvnix) = match (first, second) {
                (Some(h), None) => h,
                (Some(_), Some(_)) => {
                    return Err(raw(format!(
                        "{prog}: option '{shown}' is ambiguous; possibilities:{}\n",
                        ambiguous(name.as_str())
                    )));
                }
                _ => return Err(raw(format!("{prog}: unrecognized option '{shown}'\n"))),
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
                    Some(v) => Some(v.to_string_lossy().into_owned()), // lint: allow(lossy)
                    None => {
                        return Err(raw(format!(
                            "{prog}: option '--{lname}' requires an argument\n"
                        )));
                    }
                },
            };
            match gvnix {
                Some("keep") => {
                    got.keep = true;
                    a.keep = keep_of(&prog, &value.unwrap_or_default())?;
                }
                Some("plain") => {
                    got.plain = true;
                    a.plain = plain_of(&prog, &value.unwrap_or_default())?;
                }
                Some(other) => {
                    return Err(raw(format!("{prog}: unrecognized option '--{other}'\n")));
                }
                None => {
                    let letter = letter.unwrap_or(match lname {
                        "add-single-prunepath" => SINGLE_PATH,
                        _ => DEBUG_PRUNING,
                    });
                    step(&prog, letter, lname, value.as_deref(), &mut a, &mut got)?
                }
            }
            continue;
        }
        // A cluster of short options; the first one that takes a value takes the rest of
        // the word, whatever it starts with (glibc).
        let chars: Vec<char> = w.chars().skip(1).collect();
        let mut i = 0;
        while i < chars.len() && a.display.is_none() {
            let ch = chars[i];
            i += 1;
            let valued = match SHORT.find(ch) {
                Some(k) => SHORT.as_bytes()[k + 1..].first() == Some(&b':'),
                None => return Err(raw(format!("{prog}: invalid option -- '{ch}'\n"))),
            };
            let rest: String = chars[i..].iter().collect();
            let value = if !valued {
                None
            } else if !rest.is_empty() {
                i = chars.len();
                Some(rest)
            } else {
                match words.next() {
                    Some(v) => Some(v.to_string_lossy().into_owned()), // lint: allow(lossy)
                    None => {
                        return Err(raw(format!(
                            "{prog}: option requires an argument -- '{ch}'\n"
                        )));
                    }
                }
            };
            let long = LONG
                .iter()
                .find(|(_, l, _)| *l == Some(ch))
                .map(|(n, _, _)| *n)
                .unwrap_or("<option>");
            step(&prog, ch, long, value.as_deref(), &mut a, &mut got)?;
        }
    }
    if a.output.is_some() && (got.keep | got.plain) {
        // §2: `--keep` and `--plain` trim the weekly list; `-o` turns that list off, so
        // there is nothing for them to act on and they are refused rather than ignored.
        let name = if got.keep && got.plain {
            "--keep/--plain"
        } else if got.keep {
            "--keep"
        } else {
            "--plain"
        };
        return Err(raw(format!(
            "{prog}: {name} has nothing to trim with an explicit -o\n"
        )));
    }
    let env = |k: &str| {
        c.env
            .get(OsStr::new(k))
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let home_place = env("GVNIX_HOME").or_else(|| env("HOME").map(|h| h.join(".gvnix")));
    a.home_place = home_place;
    a.prog = prog.clone();
    a.command = command_text(&prog, &c.args);
    if operands > 0 {
        // After the whole line, without a newline (`conf.cpp:557-561`).
        return Err(raw(format!("{prog}: unexpected operand on command line")));
    }
    Ok(a)
}

/// The "already set" flags of plocate's loop.
#[derive(Default)]
struct Got {
    fs: bool,
    names: bool,
    paths: bool,
    bind: bool,
    vis: bool,
    root: bool,
    keep: bool,
    plain: bool,
}

/// One option's effect, in plocate's `switch` order (`conf.cpp:429-548`).
fn step(
    prog: &str,
    letter: char,
    long: &str,
    value: Option<&str>,
    a: &mut UpdatedbArgs,
    got: &mut Got,
) -> Result<(), UsageError> {
    let v = value.unwrap_or_default();
    match letter {
        'B' => {
            if let Some(m) = overridden(prog, &mut got.bind, "prune-bind-mounts") {
                return Err(raw(m));
            }
            a.prune_bind_mounts = Some(bool_of(prog, long, v)?);
        }
        'F' | 'N' | 'P' => {
            let (list, flag, replaced) = match letter {
                'F' => (&mut a.prune_fs, &mut got.fs, &mut a.replaced_fs),
                'N' => (&mut a.prune_names, &mut got.names, &mut a.replaced_names),
                _ => (&mut a.prune_paths, &mut got.paths, &mut a.replaced_paths),
            };
            if let Some(m) = overridden(prog, flag, long) {
                return Err(raw(m));
            }
            // plocate's `var_clear` first, then the new values (`conf.cpp:441-460`).
            list.clear();
            *replaced = true;
            crate::conf::split_values(list, v);
        }
        'U' => {
            if got.root {
                return Err(raw(format!("{prog}: --database-root specified twice\n")));
            }
            got.root = true;
            a.root = OsString::from(v);
        }
        'e' | 'f' | 'n' => {
            // `-e`/`-f`/`-n` add to what is there, and mark the list as spoken for, so a
            // later `--prunefs` still refuses to override it (`conf.cpp:462-493`).
            let (list, flag) = match letter {
                'e' => (&mut a.prune_paths, &mut got.paths),
                'f' => (&mut a.prune_fs, &mut got.fs),
                _ => (&mut a.prune_names, &mut got.names),
            };
            *flag = true;
            crate::conf::split_values(list, v);
        }
        SINGLE_PATH => a.prune_paths.push(v.to_string()),
        'l' => {
            if got.vis {
                return Err(raw(format!("{prog}: --{long} specified twice\n")));
            }
            got.vis = true;
            a.require_visibility = Some(bool_of(prog, long, v)?);
        }
        'o' => {
            // plocate tests the *current value*, not a flag: `-o ""` is empty, and so does
            // not count as having been given (`conf.cpp:515-520`), and the empty value then
            // falls back to the default after the loop (`conf.cpp:563-565`).
            if a.output.as_ref().is_some_and(|p| !p.as_os_str().is_empty()) {
                return Err(raw(format!("{prog}: --{long} specified twice")));
            }
            a.output = Some(OsString::from(v));
        }
        'v' => a.verbose = true,
        'b' => a.block_size = Some(v.to_string()),
        // §3: `-D` prints plocate's own index statistics and `--debug-pruning` dumps its
        // prune configuration; gvnix has no answer for either, so both are refused.
        'D' | DEBUG_PRUNING => return Err(UsageError::unsupported(long)),
        'h' => a.display = Some(Display::Help),
        'V' => a.display = Some(Display::Version),
        _ => return Err(UsageError::unsupported(long)),
    }
    Ok(())
}

/// plocate's `override` guard: `-f` and `--prunefs` may not both speak.
fn overridden(prog: &str, got: &mut bool, long: &str) -> Option<String> {
    if *got {
        Some(format!(
            "{prog}: --{long} would override earlier command-line argument\n"
        ))
    } else {
        *got = true;
        None
    }
}

/// plocate's `parse_bool` (`lib/parsebool.cpp:29-40`), exactly: the four spellings, and
/// the two different messages `-B` and `-l` print for anything else — `--prune-bind-mounts`
/// prints the value bare with a newline, `--require-visibility` in backquotes without one
/// (`conf.cpp:436-440`, `521-525`).
fn bool_of(prog: &str, long: &str, value: &str) -> Result<bool, UsageError> {
    match value {
        "yes" | "1" => Ok(true),
        "no" | "0" => Ok(false),
        v if long == "require-visibility" => Err(raw(format!(
            "{prog}: invalid value `{v}' of --require-visibility"
        ))),
        v => Err(raw(format!("{prog}: invalid value {v} of --{long}\n"))),
    }
}

/// `--keep` (§2, gvnix): a number of weekly databases; `0` is refused like a bad number.
fn keep_of(prog: &str, value: &str) -> Result<usize, UsageError> {
    let n = number_of(prog, "keep", value)?;
    if n == 0 {
        return Err(raw(format!(
            "{prog}: invalid value `0' of --keep (a number of databases)\n"
        )));
    }
    Ok(n)
}

/// `--plain` (§2, gvnix): the newest N weeks stay plain; `0` is allowed (§2).
fn plain_of(prog: &str, value: &str) -> Result<usize, UsageError> {
    number_of(prog, "plain", value)
}

fn number_of(prog: &str, long: &str, value: &str) -> Result<usize, UsageError> {
    value.parse::<usize>().map_err(|_| {
        raw(format!(
            "{prog}: invalid value `{value}' of --{long} (a number of databases)\n"
        ))
    })
}

/// glibc's list of an ambiguous abbreviation, in the table's order.
fn ambiguous(prefix: &str) -> String {
    LONG.iter()
        .map(|(n, _, _)| *n)
        .chain(GVNIX_LONG.iter().map(|(n, _)| *n))
        .filter(|n| n.starts_with(prefix))
        .map(|n| format!(" '--{n}'"))
        .collect()
}

/// The command line as §2's `meta.command`: the program name and the words, each quoted
/// with `\'' where it needs it, the way `gvnix describe` prints one.
fn command_text(prog: &str, args: &[OsString]) -> String {
    let mut s = String::from(prog);
    for a in args {
        let t = a.to_string_lossy().into_owned(); // lint: allow(lossy) a log line
        s.push(' ');
        if t.is_empty()
            || t.chars().any(|c| {
                matches!(
                    c,
                    ' ' | '\'' | '"' | '\\' | '|' | '&' | ';' | '$' | '`' | '<' | '>' | '(' | ')'
                )
            })
        {
            s.push('\'');
            s.push_str(&t.replace('\'', "'\\''"));
            s.push('\'');
        } else {
            s.push_str(&t);
        }
    }
    s
}

fn raw(text: String) -> UsageError {
    // plocate's own words, no "Try …" line after them, exit 1 (`conf.cpp:427`).
    UsageError::raw(text, 1)
}

/// plocate 1.1.19's `help()` (`conf.cpp:324-378`), measured with
/// `cargo xtask gnu-run updatedb -- --help`, and printed by gvnix's `-h`/`--help` with two
/// differences said inside the text itself: the `-o` default is the caller's weekly
/// database and not `/var/lib/plocate/plocate.db`, and the `gvnix:` lines name what plocate
/// has no equivalent of (§2: `--keep`/`--plain`, and the core's `--sql`/`--select`/`--emit`).
/// plocate's `-h` prints no version line, so neither does this.
pub fn help_text() -> String {
    r#"Usage: updatedb [OPTION]...
Update a plocate database.

  -f, --add-prunefs FS           omit also FS (space-separated)
  -n, --add-prunenames NAMES     omit also NAMES (space-separated)
  -e, --add-prunepaths PATHS     omit also PATHS (space-separated)
      --add-single-prunepath PATH  omit also PATH
  -U, --database-root PATH       the subtree to store in database (default "/")
  -h, --help                     print this help
  -o, --output FILE              database to update (default
                                 this week's file in your gvnix place)
  -b, --block-size SIZE          number of filenames to store
                                 in each block (default 32)
      --prune-bind-mounts FLAG   omit bind mounts (default "no")
      --prunefs FS               filesystems to omit from database
      --prunenames NAMES         directory names to omit from database
      --prunepaths PATHS         paths to omit from database
  -l, --require-visibility FLAG  check visibility before reporting files
                                 (default "yes")
  -v, --verbose                  print paths of files as they are found
  -V, --version                  print version information

The configuration defaults to values read from
`/etc/updatedb.conf'.

gvnix: -b and -l are accepted and have no effect: the database is self-optimising
      and belongs to whoever wrote it.
gvnix: --keep N and --plain N trim the weekly databases (default 4 kept, newest 2 plain).
gvnix: --sql, --select, --emit and routing work on the gvnix.locate@1 fields.

Report bugs to steinar+plocate@gunderson.no.
"#
    .to_string()
}

/// plocate's `-V` is `updatedb (plocate) 1.1.19` and the copyright block; gvnix names
/// itself and its reference, as `ps` and `ip` do, and says which plocate it matches.
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Updatedb as gvnix_applet_api::AppletImpl>::META)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args_of(argv: &[&str]) -> Result<UpdatedbArgs, UsageError> {
        let c = ParseCtx {
            prog: "updatedb".into(),
            args: argv.iter().skip(1).map(OsString::from).collect(),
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
    fn the_defaults_are_plocate_s() {
        let a = args_of(&["updatedb"]).expect("no arguments");
        assert_eq!(a.root, OsString::from("/"));
        assert_eq!(a.output, None);
        assert!(!a.verbose);
        assert_eq!(a.prune_bind_mounts, None);
        assert!(a.prune_names.is_empty());
        assert!(a.prune_paths.is_empty());
        assert!(a.prune_fs.is_empty());
        assert_eq!(a.keep, DEFAULT_KEEP);
        assert_eq!(a.plain, DEFAULT_PLAIN);
        assert_eq!(a.display, None);
    }

    #[test]
    fn every_option_reaches_its_field() {
        let a = args_of(&[
            "updatedb",
            "-U",
            "/work/t",
            "-o",
            "out.db",
            "-v",
            "-n",
            ".git .svn",
            "-e",
            "/tmp",
            "-f",
            "tmpfs nfs",
            "--prune-bind-mounts=1",
            "-l",
            "0",
            "-b",
            "32",
        ])
        .expect("all of them");
        assert_eq!(a.root, OsString::from("/work/t"));
        assert_eq!(a.output, Some(OsString::from("out.db")));
        assert!(a.verbose);
        assert_eq!(a.prune_names, [".git", ".svn"]);
        assert_eq!(a.prune_paths, ["/tmp"]);
        assert_eq!(a.prune_fs, ["tmpfs", "nfs"]);
        assert_eq!(a.prune_bind_mounts, Some(true));
        assert_eq!(a.require_visibility, Some(false));
        assert_eq!(a.block_size.as_deref(), Some("32"));
    }

    /// glibc's and plocate's own words, measured against the image's plocate 1.1.19.
    #[test]
    fn the_messages_are_the_reference_s() {
        assert_eq!(
            err(&["updatedb", "--bogus"]),
            "updatedb: unrecognized option '--bogus'\n"
        );
        assert_eq!(
            err(&["updatedb", "-3"]),
            "updatedb: invalid option -- '3'\n"
        );
        assert_eq!(
            err(&["updatedb", "x"]),
            "updatedb: unexpected operand on command line"
        );
        assert_eq!(
            err(&["updatedb", "-"]),
            "updatedb: unexpected operand on command line"
        );
        assert_eq!(
            err(&["updatedb", "--", "-U"]),
            "updatedb: unexpected operand on command line"
        );
        assert_eq!(
            err(&["updatedb", "-l"]),
            "updatedb: option requires an argument -- 'l'\n"
        );
        assert_eq!(
            err(&["updatedb", "--output"]),
            "updatedb: option '--output' requires an argument\n"
        );
        assert_eq!(
            err(&["updatedb", "-o", "a", "-o", "b"]),
            "updatedb: --output specified twice"
        );
        assert_eq!(
            err(&["updatedb", "-U", "/a", "-U", "/b"]),
            "updatedb: --database-root specified twice\n"
        );
        assert_eq!(
            err(&["updatedb", "-l", "yes", "-l", "no"]),
            "updatedb: --require-visibility specified twice\n"
        );
        assert_eq!(
            err(&["updatedb", "--prunefs", "a", "--prunefs", "b"]),
            "updatedb: --prunefs would override earlier command-line argument\n"
        );
        assert_eq!(
            err(&["updatedb", "-f", "a", "--prunefs", "b"]),
            "updatedb: --prunefs would override earlier command-line argument\n"
        );
        assert_eq!(
            err(&["updatedb", "--prune", "x"]),
            "updatedb: option '--prune' is ambiguous; possibilities: '--prune-bind-mounts' \
             '--prunefs' '--prunenames' '--prunepaths'\n"
        );
        assert_eq!(
            err(&["updatedb", "--add", "x"]),
            "updatedb: option '--add' is ambiguous; possibilities: '--add-prunefs' \
             '--add-prunenames' '--add-prunepaths' '--add-single-prunepath'\n"
        );
        assert_eq!(
            err(&["updatedb", "--verbose=1"]),
            "updatedb: option '--verbose' doesn't allow an argument\n"
        );
        assert_eq!(
            err(&["updatedb", "-l", "maybe"]),
            "updatedb: invalid value `maybe' of --require-visibility"
        );
        assert_eq!(
            err(&["updatedb", "--prune-bind-mounts", "YES"]),
            "updatedb: invalid value YES of --prune-bind-mounts\n"
        );
        assert_eq!(
            err(&["updatedb", "-B", "x"]),
            "updatedb: invalid option -- 'B'\n"
        );
    }

    /// glibc takes an unambiguous prefix of a long name, `-U` takes the next word whatever
    /// it starts with, and `-o=x` is the value `=x` while `--output=x` is `x`.
    #[test]
    fn glibc_s_own_reading_of_a_word() {
        let a = args_of(&["updatedb", "--data", "/w", "--verb", "-o", "-x"]).expect("prefixes");
        assert_eq!(a.root, OsString::from("/w"));
        assert!(a.verbose);
        assert_eq!(a.output, Some(OsString::from("-x")));
        let a = args_of(&["updatedb", "--output=x"]).expect("the equals form");
        assert_eq!(a.output, Some(OsString::from("x")));
        let a = args_of(&["updatedb", "-o=x"]).expect("a short option keeps the `='");
        assert_eq!(a.output, Some(OsString::from("=x")));
        // An empty value does not count as given, so it neither trips the twice check nor
        // stands as an output at all (`conf.cpp:515-523`).
        let a = args_of(&["updatedb", "-o", "", "-o", "x"]).expect("empty then real");
        assert_eq!(a.output, Some(OsString::from("x")));
    }

    #[test]
    fn the_add_forms_join_what_is_already_there() {
        let a = args_of(&["updatedb", "--prunenames", "a", "-n", "b", "-n", "c"]).expect("join");
        assert_eq!(a.prune_names, ["a", "b", "c"]);
        assert!(a.replaced_names);
        // the add form marks the list spoken for too, so a later replace form refuses
        // (measured: `updatedb: --prunenames would override earlier command-line argument`)
        assert!(args_of(&["updatedb", "-n", "a", "--prunenames", "b"]).is_err());
        let a = args_of(&["updatedb", "-e", "", "--add-single-prunepath", "one path"])
            .expect("nothing then one");
        assert_eq!(a.prune_paths, ["one path"]);
    }

    /// `-h` and `-V` stop the line where they stand; a bad option before them is still the
    /// error (04 §2's glibc order, which plocate has on its own).
    #[test]
    fn help_and_version_stop_where_they_stand() {
        assert_eq!(
            args_of(&["updatedb", "--help", "--bogus"])
                .expect("help wins")
                .display,
            Some(Display::Help)
        );
        assert_eq!(
            args_of(&["updatedb", "-vh", "junk"])
                .expect("help wins again")
                .display,
            Some(Display::Help)
        );
        assert_eq!(
            err(&["updatedb", "--bogus", "--help"]),
            "updatedb: unrecognized option '--bogus'\n"
        );
        assert_eq!(
            args_of(&["updatedb", "-V"]).expect("version").display,
            Some(Display::Version)
        );
    }

    #[test]
    fn gvnix_s_two_options() {
        let a = args_of(&["updatedb", "--keep", "2", "--plain", "0"]).expect("both");
        assert_eq!(a.keep, 2);
        assert_eq!(a.plain, 0);
        assert!(a.weekly_output());
        assert_eq!(
            err(&["updatedb", "--keep", "x"]),
            "updatedb: invalid value `x' of --keep (a number of databases)\n"
        );
        // §2: `0` is refused like a bad number for --keep, and allowed for --plain.
        assert_eq!(
            err(&["updatedb", "--keep", "0"]),
            "updatedb: invalid value `0' of --keep (a number of databases)\n"
        );
        assert_eq!(
            err(&["updatedb", "--plain", "x"]),
            "updatedb: invalid value `x' of --plain (a number of databases)\n"
        );
    }

    /// §3: plocate's `-D` prints statistics about its own index, and `--debug-pruning`
    /// dumps the prune configuration; gvnix has no answer for either.
    #[test]
    fn the_debug_options_are_refused() {
        assert!(args_of(&["updatedb", "-D"]).is_err());
        assert!(args_of(&["updatedb", "--debug-pruning"]).is_err());
    }

    /// `-h` is plocate's `help()` text (`conf.cpp:324-378`, measured), with the two gvnix
    /// differences named inside it. `--help`/`--version` print gvnix's text and so are not
    /// gnu-diff rows (as in `du`); this pins the shape: plocate's opening, plocate's option
    /// order and wording, and every §2 option present, which is also what G11 asks of
    /// `--help`.
    #[test]
    fn help_is_plocate_s_text_with_the_gvnix_differences_said() {
        let h = help_text();
        let lines: Vec<&str> = h.lines().collect();
        assert_eq!(lines[0], "Usage: updatedb [OPTION]...");
        assert_eq!(lines[1], "Update a plocate database.");
        assert_eq!(
            lines[lines.len() - 1],
            "Report bugs to steinar+plocate@gunderson.no."
        );
        // plocate's own wording, in plocate's order (`-f`, `-n`, `-e` first)
        for l in [
            "  -f, --add-prunefs FS           omit also FS (space-separated)",
            "  -n, --add-prunenames NAMES     omit also NAMES (space-separated)",
            "  -e, --add-prunepaths PATHS     omit also PATHS (space-separated)",
            "      --add-single-prunepath PATH  omit also PATH",
            r#"  -U, --database-root PATH       the subtree to store in database (default "/")"#,
            "  -h, --help                     print this help",
            "      --prune-bind-mounts FLAG   omit bind mounts (default \"no\")",
            "      --prunefs FS               filesystems to omit from database",
            "      --prunenames NAMES         directory names to omit from database",
            "      --prunepaths PATHS         paths to omit from database",
            "  -l, --require-visibility FLAG  check visibility before reporting files",
            "  -v, --verbose                  print paths of files as they are found",
            "  -V, --version                  print version information",
            "`/etc/updatedb.conf'.",
        ] {
            assert!(h.contains(l), "missing from --help: {l}");
        }
        assert!(
            h.contains("this week's file in your gvnix place)"),
            "-o default"
        );
        assert!(h.contains("gvnix: --keep N and --plain N"));
        // G11: every option of §2's in-scope list is named
        for o in [
            "-U",
            "--database-root",
            "-o",
            "--output",
            "-v",
            "--verbose",
            "-V",
            "--version",
            "-h",
            "--help",
            "-e",
            "--add-prunepaths",
            "-n",
            "--add-prunenames",
            "-f",
            "--add-prunefs",
            "--add-single-prunepath",
            "--prunepaths",
            "--prunenames",
            "--prunefs",
            "--prune-bind-mounts",
            "-l",
            "--require-visibility",
            "-b",
            "--block-size",
            "--keep",
            "--plain",
        ] {
            assert!(h.contains(o), "--help does not list {o}");
        }
        assert!(version_text().starts_with("updatedb 1.1.19 (gvnix, plocate compatible)\n"));
    }

    #[test]
    fn the_command_accepts_what_glibc_accepts() {
        // `command()` must not be the one that says no, or the message would be clap's.
        for argv in [
            vec!["updatedb"],
            vec!["updatedb", "-v", "-U", "/"],
            vec!["updatedb", "--", "-x"],
            vec!["updatedb", "operand"],
        ] {
            command()
                .try_get_matches_from(argv.iter().map(OsString::from))
                .unwrap_or_else(|e| panic!("{argv:?}: {e}"));
        }
    }
}
