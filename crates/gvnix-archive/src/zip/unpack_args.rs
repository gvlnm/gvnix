//! The command line of `unzip` (`unzip.c`).

use super::data::HARMLESS;
use super::options::{Spec, Takes, Word, no, read, yes};
use crate::names::{Pattern, Rule};
use gvnix_applet_api::prelude::*;
use std::sync::{Arc, OnceLock};

/// A mistake on the command line.
const USAGE: u8 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Extract,
    /// `-l`
    List,
    /// `-v`
    Long,
    /// `-Z`
    Info(Info),
    /// `-t`
    Test,
    /// `-p`
    Pipe,
    /// `-c`
    Screen,
    /// `-z`
    Comment,
}

/// `-Z` and what follows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Info {
    pub names_only: bool,
    /// A line for each member: not with `-Zh` or `-Zt` alone.
    pub lines: bool,
    pub header: bool,
    pub totals: bool,
}

/// What happens to files that are there already.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Old {
    #[default]
    Ask,
    Keep,
    Replace,
}

#[derive(Clone, Debug)]
pub struct UnzipArgs {
    /// `-h`, or nothing at all.
    pub help: bool,
    pub about: bool,
    pub action: Action,
    /// As typed, `-`: the stage input.
    pub archive: OsString,
    pub members: Vec<Pattern>,
    pub exclude: Vec<Pattern>,
    pub dir: Option<OsString>,
    pub old: Old,
    /// `-f`, `-u`: only what is newer than the file.
    pub newer: bool,
    /// `-f`: nothing that is not there.
    pub freshen: bool,
    pub junk_paths: bool,
    pub quiet: u8,
    pub owners: bool,
    pub special_modes: bool,
    /// `-D`: 1 for folders, 2 for everything.
    pub no_times: u8,
    /// How much larger than the archive its contents may be; 0: anything.
    pub max_ratio: u64,
    /// How much of an input is stored before it is read.
    pub max_input: u64,
    pub tz: Tz,
    pub stdin_tty: bool,
    /// Set when the archive was read. The list has a heading only then.
    pub opened: Arc<OnceLock<Opened>>,
}

/// What the heading of a list says about the archive.
#[derive(Clone, Debug)]
pub struct Opened {
    /// As it was found, with `.zip`.
    pub name: OsString,
    pub comment: Vec<u8>,
    pub size: u64,
    pub members: u64,
}

impl UnzipArgs {
    pub fn is_stdin(&self) -> bool {
        self.archive == "-"
    }

    /// The output is rows.
    pub fn lists(&self) -> bool {
        matches!(self.action, Action::List | Action::Long | Action::Info(_))
    }

    pub fn extracts(&self) -> bool {
        self.action == Action::Extract
    }
}

use Takes::{List, Nothing, One};

static SPECS: &[Spec] = &[
    yes("l", "list", Nothing, "list the members"),
    yes(
        "v",
        "verbose",
        Nothing,
        "list them with more columns; alone: the version",
    ),
    yes(
        "Z",
        "zipinfo",
        Nothing,
        "list them as zipinfo does (-Z1: only names)",
    ),
    yes("t", "test", Nothing, "test the members"),
    yes(
        "p",
        "pipe",
        Nothing,
        "write the contents to the output, nothing else",
    ),
    yes("c", "stdout", Nothing, "the same with names"),
    yes("z", "comment", Nothing, "print the comment of the archive"),
    yes(
        "f",
        "freshen",
        Nothing,
        "replace files that are older, make none",
    ),
    yes(
        "u",
        "update",
        Nothing,
        "replace files that are older, and make new ones",
    ),
    yes("x", "exclude", List, "without the members that match"),
    yes("d", "directory", One, "unpack into this folder"),
    yes("n", "never-overwrite", Nothing, "never replace a file"),
    yes("o", "overwrite", Nothing, "replace files without asking"),
    yes(
        "j",
        "junk-paths",
        Nothing,
        "no folders: everything into one",
    ),
    yes(
        "C",
        "ignore-case",
        Nothing,
        "names match in upper and lower case",
    ),
    yes("q", "quiet", Nothing, "print less; -qq: nothing"),
    yes(
        "X",
        "restore-owner",
        Nothing,
        "give files to the owners in the archive",
    ),
    yes(
        "K",
        "keep-special",
        Nothing,
        "keep set-user-ID, set-group-ID and sticky bits",
    ),
    yes(
        "D",
        "no-dir-times",
        Nothing,
        "no stored times for folders; -DD: for nothing",
    ),
    yes(
        "b",
        "binary",
        Nothing,
        "no effect: contents are never changed",
    ),
    yes(
        "",
        "max-ratio",
        One,
        "refuse archives that grow more than N times (default 200, from 1 GiB on; 0: no limit)",
    ),
    yes(
        "",
        "max-input",
        One,
        "how much of an input from a pipe or the network is stored (default 8G)",
    ),
    yes("h", "help", Nothing, "display this help and exit"),
    yes(
        "",
        "version",
        Nothing,
        "output version information and exit",
    ),
    no("a", "text", Nothing),
    no("B", "backup-old", Nothing),
    no("L", "lowercase", Nothing),
    no("M", "more", Nothing),
    no("O", "dos-charset", One),
    no("I", "unix-charset", One),
    no("P", "password", One),
    no("s", "spaces", Nothing),
    no("T", "timestamp", Nothing),
    no("U", "escape-unicode", Nothing),
    no("V", "vms-versions", Nothing),
    no("W", "wild-stop-dirs", Nothing),
    no(":", "parent-folders", Nothing),
    no("^", "control-characters", Nothing),
    no("$", "volume-label", Nothing),
];

pub const HELP: &str = "\
Examples:
  unzip -l a.zip                   what is in it
  unzip a.zip -d folder            unpack it into a folder
  unzip a.zip '*.txt' -x 'old/*'   only some of it
  unzip -p a.zip data.csv | sort   a member as a stream
  unzip -l a.zip --sql 'WHERE size > 1000000 ORDER BY size DESC'
  curl -s URL | unzip -l -         from a pipe

Patterns are compared with the whole name; * matches slashes, too.
Nothing is written outside of the folder, whatever names and links the archive has.
";

pub fn command(version: &'static str) -> clap::Command {
    super::options::command(
        "unzip",
        version,
        "List, test and unpack the members of a zip archive.",
        SPECS,
    )
    .override_usage("unzip [options] archive [members...] [-x members] [-d folder]")
    .after_help(HELP)
}

fn usage(s: impl std::fmt::Display) -> UsageError {
    UsageError::raw(format!("unzip: {s}\n"), USAGE)
}

fn refused(s: &Spec) -> UsageError {
    let n = s.name();
    usage(match s.short {
        "P" => format!("{n} is not supported: gvnix reads no encrypted members"),
        ":" => format!("{n} is not supported: gvnix never unpacks outside of the folder"),
        "^" => format!("{n} is not supported: names are kept as they are, and shown with ^X"),
        _ => format!("{n} (--{}) is not supported by gvnix yet", s.long),
    })
}

/// `200`, `8G`.
fn number(v: &OsStr, o: &str) -> Result<u64, UsageError> {
    let s = v.to_str().unwrap_or("");
    let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    let unit = match &s[end..] {
        "" => Some(0),
        "K" | "k" => Some(10),
        "M" => Some(20),
        "G" => Some(30),
        "T" => Some(40),
        _ => None,
    };
    (|| s[..end].parse::<u64>().ok()?.checked_mul(1 << unit?))().ok_or_else(|| {
        usage(format!(
            "{o}: {} is not a number",
            super::text::name(v.as_encoded_bytes())
        ))
    })
}

/// The letters after `-Z`.
fn zipinfo(args: &[OsString]) -> Option<Result<(Info, Vec<OsString>), UsageError>> {
    let first = args.first()?.as_encoded_bytes().strip_prefix(b"-Z")?;
    let mut i = Info {
        names_only: false,
        lines: true,
        header: false,
        totals: false,
    };
    let mut short = false;
    let mut left = 1;
    let mut rest = Vec::new();
    // an option of its own, too: -Z -1
    let more = args[1..]
        .iter()
        .take_while(|a| {
            let b = a.as_encoded_bytes();
            b.len() > 1 && b[0] == b'-' && b[1..].iter().all(|c| b"12sht".contains(c))
        })
        .map(|a| &a.as_encoded_bytes()[1..]);
    for part in std::iter::once(first).chain(more) {
        left += usize::from(!std::ptr::eq(part, first));
        for c in part {
            match c {
                b'1' | b'2' => i.names_only = true,
                b's' => short = true,
                b'h' => i.header = true,
                b't' => i.totals = true,
                b'C' | b'q' | b'x' => rest.push(OsString::from(format!("-{}", *c as char))),
                c => {
                    return Some(Err(usage(format!(
                        "-Z{}: of zipinfo, gvnix supports -1, -2, -s, -h and -t",
                        super::text::name(&[*c])
                    ))));
                }
            }
        }
    }
    i.lines = short || i.names_only || !i.header && !i.totals;
    rest.extend_from_slice(&args[left..]);
    Some(Ok((i, rest)))
}

pub fn parse(c: &ParseCtx) -> Result<UnzipArgs, UsageError> {
    let mut a = UnzipArgs {
        help: false,
        about: false,
        action: Action::Extract,
        archive: OsString::new(),
        members: Vec::new(),
        exclude: Vec::new(),
        dir: None,
        old: Old::Ask,
        newer: false,
        freshen: false,
        junk_paths: false,
        quiet: 0,
        owners: false,
        special_modes: false,
        no_times: 0,
        max_ratio: 200,
        max_input: 8 * HARMLESS,
        tz: c.tz(),
        stdin_tty: c.stdin_tty,
        opened: Arc::new(OnceLock::new()),
    };
    let mut args = c.args.clone();
    let mut action: Option<(Action, &str)> = None;
    let info = zipinfo(&args).transpose()?;
    if let Some((i, rest)) = info {
        action = Some((Action::Info(i), "Z"));
        args = rest;
    }
    let mut verbose = false;
    let mut ignore_case = false;
    let (mut names, mut exclude) = (Vec::new(), Vec::new());
    for w in read(&args, SPECS).map_err(|e| usage(e.text()))? {
        let (s, v) = match w {
            Word::Name(n) => {
                names.push(n);
                continue;
            }
            Word::Option(s, v) => (s, v),
        };
        if s.help.is_none() {
            return Err(refused(s));
        }
        let new = match s.long {
            "list" => Some(Action::List),
            "test" => Some(Action::Test),
            "pipe" => Some(Action::Pipe),
            "stdout" => Some(Action::Screen),
            "comment" => Some(Action::Comment),
            _ => None,
        };
        if let Some(n) = new {
            if let Some((_, o)) = action.filter(|(o, _)| *o != n) {
                return Err(usage(format!("-{o} and -{} do not fit together", s.short)));
            }
            action = Some((n, s.short));
            continue;
        }
        match s.long {
            "verbose" => verbose = true,
            "zipinfo" => return Err(usage("-Z must be the first option")),
            "freshen" => (a.freshen, a.newer) = (true, true),
            "update" => a.newer = true,
            "exclude" => exclude.extend(v),
            "directory" => {
                if a.dir.is_some() {
                    return Err(usage("-d was given twice"));
                }
                a.dir = v.into_iter().next().filter(|d| !d.is_empty());
                if a.dir.is_none() {
                    return Err(usage(
                        "must specify directory to which to extract with -d option",
                    ));
                }
            }
            // the last one counts, but never to overwrite is the stronger wish
            "never-overwrite" => a.old = Old::Keep,
            "overwrite" if a.old != Old::Keep => a.old = Old::Replace,
            "junk-paths" => a.junk_paths = true,
            "ignore-case" => ignore_case = true,
            "quiet" => a.quiet = a.quiet.saturating_add(1),
            "restore-owner" => a.owners = true,
            "keep-special" => a.special_modes = true,
            "no-dir-times" => a.no_times = a.no_times.saturating_add(1),
            "max-ratio" => a.max_ratio = number(&v[0], "--max-ratio")?,
            "max-input" => a.max_input = number(&v[0], "--max-input")?,
            "help" => {
                a.help = true;
                return Ok(a);
            }
            _ => {}
        }
    }
    a.action = match action {
        Some((Action::List, _)) | None if verbose => Action::Long,
        Some((x, _)) => x,
        None => Action::Extract,
    };
    let rule = Rule {
        wildcards: true,
        anchored: true,
        ignore_case,
        match_slash: true,
        below: false,
    };
    let patterns = |v: Vec<OsString>| -> Vec<Pattern> {
        v.into_iter()
            .map(|p| Pattern {
                text: p.as_encoded_bytes().to_vec(),
                rule,
            })
            .collect()
    };
    a.exclude = patterns(exclude);
    if c.options_cut {
        return Ok(a);
    }
    if names.is_empty() {
        if verbose && c.args.len() == 1 {
            a.about = true;
            return Ok(a);
        }
        if c.args.is_empty() {
            a.help = true;
            return Ok(a);
        }
        return Err(usage(
            "the name of the archive is missing (- for the input)",
        ));
    }
    a.archive = names.remove(0);
    a.members = patterns(names);
    // as zipinfo: a heading and totals for the whole archive, none for some members
    if let Action::Info(i) = &mut a.action
        && i.lines
        && !i.names_only
        && !i.header
        && !i.totals
        && a.members.is_empty()
    {
        (i.header, i.totals) = (true, true);
    }
    if a.is_stdin() && a.stdin_tty {
        return Err(usage("cannot read an archive from the terminal"));
    }
    if a.dir.is_some() && !a.extracts() {
        return Err(usage("-d fits only to unpacking"));
    }
    Ok(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(args: &[&str]) -> Result<UnzipArgs, UsageError> {
        parse(&ParseCtx {
            prog: "unzip".into(),
            args: args.iter().map(OsString::from).collect(),
            ..Default::default()
        })
    }

    #[test]
    fn command_lines() {
        let a = parsed(&["-oq", "a.zip", "b", "-x", "c", "d", "-d", "e"]).unwrap();
        assert_eq!((a.old, a.quiet, a.exclude.len()), (Old::Replace, 1, 2));
        assert_eq!(a.dir.as_deref(), Some(OsStr::new("e")));
        assert_eq!(parsed(&["-lv", "a"]).unwrap().action, Action::Long);
        assert_eq!(parsed(&["-tv", "a"]).unwrap().action, Action::Test);
        assert!(parsed(&["-v"]).unwrap().about);
        assert!(parsed(&[]).unwrap().help);
        assert_eq!(parsed(&["-n", "-o", "a"]).unwrap().old, Old::Keep);
        let a = parsed(&["--max-input=1M", "--max-ratio", "0", "a"]).unwrap();
        assert_eq!((a.max_input, a.max_ratio), (1 << 20, 0));
    }

    #[test]
    fn zipinfo_mode() {
        let info = |args: &[&str]| match parsed(args).unwrap().action {
            Action::Info(i) => (i.names_only, i.header, i.totals),
            _ => panic!("{args:?}"),
        };
        assert_eq!(info(&["-Z", "a"]), (false, true, true));
        assert_eq!(info(&["-Z1", "a"]), (true, false, false));
        assert_eq!(info(&["-Z", "-1", "a"]), (true, false, false));
        assert_eq!(info(&["-Zt", "a"]), (false, false, true));
        assert_eq!(info(&["-Zh", "a"]), (false, true, false));
        assert_eq!(info(&["-Zs", "a"]), (false, true, true));
        assert_eq!(info(&["-Z", "a", "b"]), (false, false, false));
        assert!(parsed(&["-Zv", "a"]).is_err());
        assert!(parsed(&["-l", "-Z", "a"]).is_err());
    }

    #[test]
    fn what_does_not_fit() {
        for (args, want) in [
            (&["-a", "a"][..], "--text"),
            (&["-P", "x", "a"], "encrypted"),
            (&["-:", "a"], "never unpacks outside"),
            (&["-lt", "a"], "do not fit"),
            (&["-l"], "archive is missing"),
            (&["-l", "a", "-d", "b"], "-d fits only"),
            (&["a", "-d"], "requires a value"),
            (&["--max-ratio=x", "a"], "not a number"),
        ] {
            let e = parsed(args).unwrap_err();
            assert!(e.message.contains(want), "{args:?}: {}", e.message);
            assert_eq!(e.code, Some(10));
        }
    }
}
