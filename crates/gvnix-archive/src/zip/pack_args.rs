//! The command line of `zip` (`zip.c`).

use super::format::Method;
use super::options::{Spec, Takes, Word, no, read, yes};
use crate::names::{Pattern, Rule};
use gvnix_applet_api::prelude::*;

/// A mistake on the command line.
const USAGE: u8 = 16;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// Add and replace.
    #[default]
    Add,
    /// The same with files that are newer only.
    Update,
    /// Only what is in the archive already, and newer.
    Freshen,
    Delete,
}

/// `-x`, `-i`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Filter {
    Pattern(Pattern),
    /// `-x@FILE`: a pattern on each line.
    File(OsString, Rule),
}

#[derive(Clone, Debug)]
pub struct ZipArgs {
    /// `-h`, or nothing to do but to explain itself.
    pub help: bool,
    /// `-v` alone.
    pub about: bool,
    pub mode: Mode,
    /// As typed, `-`: the output.
    pub archive: OsString,
    pub names: Vec<OsString>,
    /// `-@`.
    pub names_from_input: bool,
    pub exclude: Vec<Filter>,
    /// `None`: everything.
    pub include: Option<Vec<Filter>>,
    pub recurse: bool,
    pub junk_paths: bool,
    pub no_dirs: bool,
    pub quiet: bool,
    pub verbose: bool,
    pub remove: bool,
    pub symlinks: bool,
    /// `-X`: no times in UTC, no owners.
    pub plain: bool,
    pub test: bool,
    pub wildcards: bool,
    pub method: Method,
    pub level: u32,
    /// Files with these endings are stored.
    pub stored: Vec<OsString>,
    pub tz: Tz,
    pub stdin_tty: bool,
    pub stdout_tty: bool,
}

impl ZipArgs {
    pub fn to_output(&self) -> bool {
        self.archive == "-"
    }

    /// The name of the file: `.zip` is added when there is no dot in it.
    pub fn file(&self) -> OsString {
        let b = self.archive.as_encoded_bytes();
        let leaf = b.rsplit(|c| std::path::is_separator(*c as char)).next();
        let mut f = self.archive.clone();
        if !self.to_output() && !leaf.unwrap_or(b).contains(&b'.') {
            f.push(".zip");
        }
        f
    }

    /// Reads names or a file from the stage input.
    pub fn reads_input(&self) -> bool {
        self.names_from_input || self.names.iter().any(|n| n == "-")
    }
}

use Takes::{List, Nothing, One};

static SPECS: &[Spec] = &[
    yes(
        "r",
        "recurse-paths",
        Nothing,
        "folders with everything that is in them",
    ),
    yes(
        "j",
        "junk-paths",
        Nothing,
        "store the last part of names only",
    ),
    yes(
        "D",
        "no-dir-entries",
        Nothing,
        "store no folders as members of their own",
    ),
    yes(
        "u",
        "update",
        Nothing,
        "add files, and replace those that are newer",
    ),
    yes(
        "f",
        "freshen",
        Nothing,
        "replace members by newer files, add nothing",
    ),
    yes("d", "delete", Nothing, "delete members whose names match"),
    yes(
        "m",
        "move",
        Nothing,
        "remove the files once the archive is complete",
    ),
    yes(
        "x",
        "exclude",
        List,
        "leave out names that match, up to the next option or @",
    ),
    yes(
        "i",
        "include",
        List,
        "take only names that match, up to the next option or @",
    ),
    yes(
        "@",
        "names-stdin",
        Nothing,
        "read names from the input, one on each line",
    ),
    yes(
        "y",
        "symlinks",
        Nothing,
        "store symbolic links as links, not what they lead to",
    ),
    yes(
        "X",
        "no-extra",
        Nothing,
        "store no owners, and times only as MS-DOS has them",
    ),
    yes(
        "T",
        "test",
        Nothing,
        "test the new archive before it takes the place of the old one",
    ),
    yes("q", "quiet", Nothing, "print nothing but errors"),
    yes("v", "verbose", Nothing, "print sizes; alone: the version"),
    yes("0", "store", Nothing, "do not pack"),
    yes("1", "compress-1", Nothing, "pack fast"),
    yes("2", "compress-2", Nothing, "level 2"),
    yes("3", "compress-3", Nothing, "level 3"),
    yes("4", "compress-4", Nothing, "level 4"),
    yes("5", "compress-5", Nothing, "level 5"),
    yes("6", "compress-6", Nothing, "the default"),
    yes("7", "compress-7", Nothing, "level 7"),
    yes("8", "compress-8", Nothing, "level 8"),
    yes("9", "compress-9", Nothing, "pack well"),
    yes("Z", "compression-method", One, "store, deflate or bzip2"),
    yes(
        "n",
        "suffixes",
        One,
        "do not pack files with these endings (.gz:.jpg)",
    ),
    yes(
        "nw",
        "no-wild",
        Nothing,
        "names and patterns are names, not patterns",
    ),
    yes(
        "g",
        "grow",
        Nothing,
        "no effect: the archive is always written anew",
    ),
    yes("h", "help", Nothing, "display this help and exit"),
    yes(
        "",
        "version",
        Nothing,
        "output version information and exit",
    ),
    no("R", "recurse-patterns", Nothing),
    no("FS", "filesync", Nothing),
    no("DF", "difference-archive", Nothing),
    no("U", "copy-entries", Nothing),
    no("O", "output-file", One),
    no("t", "from-date", One),
    no("tt", "before-date", One),
    no("l", "to-crlf", Nothing),
    no("ll", "from-crlf", Nothing),
    no("c", "entry-comments", Nothing),
    no("z", "archive-comment", Nothing),
    no("o", "latest-time", Nothing),
    no("e", "encrypt", Nothing),
    no("P", "password", One),
    no("A", "adjust-sfx", Nothing),
    no("J", "junk-sfx", Nothing),
    no("F", "fix", Nothing),
    no("FF", "fixfix", Nothing),
    no("FI", "fifo", Nothing),
    no("fz", "force-zip64", Nothing),
    no("b", "temp-path", One),
    no("s", "split-size", One),
    no("sp", "split-pause", Nothing),
    no("sb", "split-bell", Nothing),
    no("sv", "split-verbose", Nothing),
    no("sf", "show-files", Nothing),
    no("su", "show-unicode", Nothing),
    no("sU", "show-just-unicode", Nothing),
    no("sc", "show-command", Nothing),
    no("sd", "show-debug", Nothing),
    no("so", "show-options", Nothing),
    no("S", "system-hidden", Nothing),
    no("AS", "archive-set", Nothing),
    no("AC", "archive-clear", Nothing),
    no("TT", "unzip-command", One),
    no("UN", "unicode", One),
    no("MM", "must-match", Nothing),
    no("ic", "ignore-case", Nothing),
    no("ws", "wild-stop-dirs", Nothing),
    no("RE", "regex", Nothing),
    no("k", "DOS-names", Nothing),
    no("L", "license", Nothing),
    no("h2", "more-help", Nothing),
    no("db", "display-bytes", Nothing),
    no("dc", "display-counts", Nothing),
    no("dd", "display-dots", Nothing),
    no("dg", "display-globaldots", Nothing),
    no("ds", "dot-size", One),
    no("du", "display-usize", Nothing),
    no("dv", "display-volume", Nothing),
    no("lf", "logfile-path", One),
    no("la", "log-append", Nothing),
    no("li", "log-info", Nothing),
];

pub const HELP: &str = "\
Examples:
  zip -r a.zip folder              store a folder and everything in it
  zip -r a.zip . -x '*.o' '.git/*'   without some of it
  zip -u a.zip report.txt          replace a member if the file is newer
  zip -d a.zip 'old/*'             delete members
  zip -r - folder | ssh host 'cat > a.zip'

Patterns are compared with the whole stored name; * matches slashes, too.
An existing archive is replaced only when the new one is complete.
";

pub fn command(version: &'static str) -> clap::Command {
    super::options::command(
        "zip",
        version,
        "Put files into a zip archive, or change what is in one.",
        SPECS,
    )
    .override_usage("zip [options] archive [names...] [-x patterns] [-i patterns]")
    .after_help(HELP)
}

fn usage(s: impl std::fmt::Display) -> UsageError {
    UsageError::raw(
        format!("zip error: Invalid command arguments ({s})\n"),
        USAGE,
    )
}

/// What an option that is refused would take.
fn refused(s: &Spec) -> UsageError {
    let n = s.name();
    usage(match s.short {
        "e" | "P" => format!(
            "{n} is not supported by gvnix: the encryption of zip 3.0 is broken since 1994, and \
             unzip 6.0 reads no other; encrypt the whole archive with another tool"
        ),
        "F" | "FF" => format!("{n} (repairing archives) is not supported by gvnix yet"),
        _ => format!("{n} (--{}) is not supported by gvnix yet", s.long),
    })
}

pub fn parse(c: &ParseCtx) -> Result<ZipArgs, UsageError> {
    let mut a = ZipArgs {
        help: false,
        about: false,
        mode: Mode::Add,
        archive: OsString::new(),
        names: Vec::new(),
        names_from_input: false,
        exclude: Vec::new(),
        include: None,
        recurse: false,
        junk_paths: false,
        no_dirs: false,
        quiet: false,
        verbose: false,
        remove: false,
        symlinks: false,
        plain: false,
        test: false,
        wildcards: true,
        method: Method::Deflate,
        level: 6,
        stored: [".Z", ".zip", ".zoo", ".arc", ".lzh", ".arj"]
            .map(OsString::from)
            .to_vec(),
        tz: c.tz(),
        stdin_tty: c.stdin_tty,
        stdout_tty: c.stdout_tty,
    };
    let mut mode: Option<(Mode, &str)> = None;
    let mut names = Vec::new();
    let (mut include, mut exclude) = (Vec::new(), Vec::new());
    for w in read(&c.args, SPECS).map_err(|e| usage(e.text()))? {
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
        let m = match s.long {
            "update" => Some(Mode::Update),
            "freshen" => Some(Mode::Freshen),
            "delete" => Some(Mode::Delete),
            _ => None,
        };
        if let Some(m) = m {
            if let Some((_, other)) = mode.filter(|(o, _)| *o != m) {
                return Err(usage(format!(
                    "specify just one action: -{other} or -{}",
                    s.short
                )));
            }
            mode = Some((m, s.short));
            continue;
        }
        match s.long {
            "recurse-paths" => a.recurse = true,
            "junk-paths" => a.junk_paths = true,
            "no-dir-entries" => a.no_dirs = true,
            "move" => a.remove = true,
            "exclude" => exclude.extend(v),
            "include" => include.extend(v),
            "names-stdin" => a.names_from_input = true,
            "symlinks" => a.symlinks = true,
            "no-extra" => a.plain = true,
            "test" => a.test = true,
            "quiet" => a.quiet = true,
            "verbose" => a.verbose = true,
            "no-wild" => a.wildcards = false,
            "store" => a.level = 0,
            "compression-method" => {
                a.method = match v[0].to_str() {
                    Some("store") => Method::Stored,
                    Some("deflate") => Method::Deflate,
                    Some("bzip2") => Method::Bzip2,
                    _ => {
                        return Err(usage(format!(
                            "unknown compression method: {}",
                            super::text::name(v[0].as_encoded_bytes())
                        )));
                    }
                }
            }
            "suffixes" => {
                a.stored = (v[0].as_encoded_bytes())
                    .split(|b| matches!(b, b':' | b';'))
                    .filter(|s| !s.is_empty())
                    .map(gvnix_compress::opts::os_from_bytes)
                    .collect();
            }
            "help" => {
                a.help = true;
                return Ok(a);
            }
            l => {
                if let Some(n) = l.strip_prefix("compress-") {
                    a.level = n.parse().unwrap_or(6);
                }
            }
        }
    }
    let rule = Rule {
        wildcards: a.wildcards,
        anchored: true,
        ignore_case: false,
        match_slash: true,
        below: false,
    };
    let filters = |v: Vec<OsString>| -> Vec<Filter> {
        v.into_iter()
            .map(|p| match p.as_encoded_bytes() {
                [b'@', f @ ..] if !f.is_empty() => {
                    Filter::File(gvnix_compress::opts::os_from_bytes(f), rule)
                }
                b => Filter::Pattern(Pattern {
                    text: b.strip_prefix(b"./").unwrap_or(b).to_vec(),
                    rule,
                }),
            })
            .collect()
    };
    a.exclude = filters(exclude);
    a.include = (!include.is_empty()).then(|| filters(include));
    a.mode = mode.map(|m| m.0).unwrap_or_default();
    if c.options_cut {
        return Ok(a);
    }
    if names.is_empty() {
        if a.verbose && c.args.len() == 1 {
            a.about = true;
            return Ok(a);
        }
        // as a filter: `a | zip | b`
        if c.stdin_tty || mode.is_some() {
            return Err(usage("the name of the archive is missing"));
        }
        names = vec!["-".into(); if a.names_from_input { 1 } else { 2 }];
    }
    a.archive = names.remove(0);
    a.names = names;
    if a.archive.is_empty() {
        return Err(usage("the name of the archive is empty"));
    }
    if a.to_output() {
        let what = match a.mode {
            Mode::Add => None,
            Mode::Update => Some("-u"),
            Mode::Freshen => Some("-f"),
            Mode::Delete => Some("-d"),
        };
        let what = what.or(a.test.then_some("-T"));
        if let Some(o) = what {
            return Err(usage(format!(
                "{o} needs an archive in a file, not the output"
            )));
        }
        if a.remove {
            return Err(usage(
                "-m with the output as the archive: nobody knows whether it arrived",
            ));
        }
        if c.stdout_tty {
            return Err(usage("cannot write zip file to terminal"));
        }
    }
    if a.names_from_input && a.names.iter().any(|n| n == "-") {
        return Err(usage("-@ and the name - both read the input"));
    }
    if a.mode == Mode::Delete {
        if a.remove || a.recurse {
            let o = if a.remove { "-m" } else { "-r" };
            return Err(usage(format!("{o} does not fit to -d")));
        }
        if a.names.iter().any(|n| n == "-") {
            return Err(usage("- does not fit to -d"));
        }
    }
    if a.recurse && a.names.is_empty() && !a.names_from_input && a.mode == Mode::Add {
        return Err(usage("nothing to select from"));
    }
    Ok(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(args: &[&str]) -> Result<ZipArgs, UsageError> {
        parse(&ParseCtx {
            prog: "zip".into(),
            args: args.iter().map(OsString::from).collect(),
            ..Default::default()
        })
    }

    #[test]
    fn command_lines() {
        let a = parsed(&["-r9q", "a", "x", "-x", "*.o", "./b"]).unwrap();
        assert!(a.recurse && a.quiet && a.level == 9);
        assert_eq!(a.file(), "a.zip");
        assert_eq!(a.exclude.len(), 2);
        assert!(matches!(&a.exclude[1], Filter::Pattern(p) if p.text == b"b"));
        let a = parsed(&["d.x/a", "-i@list"]).unwrap();
        assert_eq!(a.file(), "d.x/a.zip");
        assert!(matches!(&a.include.unwrap()[0], Filter::File(f, _) if f == "list"));
        let a = parsed(&[]).unwrap();
        assert!(a.to_output() && a.names == ["-"]);
        assert!(parsed(&["-v"]).unwrap().about);
        assert!(parsed(&["-h"]).unwrap().help);
        assert_eq!(parsed(&["-d", "a.zip", "x"]).unwrap().mode, Mode::Delete);
        assert_eq!(parsed(&["-n.gz:.xz", "a", "b"]).unwrap().stored.len(), 2);
    }

    #[test]
    fn what_does_not_fit() {
        for (args, want) in [
            (&["-e", "a", "b"][..], "broken"),
            (&["-FF", "a"], "-FF (repairing"),
            (&["-ws", "a"], "--wild-stop-dirs"),
            (&["-Y"], "short option 'Y' not supported"),
            (&["-u", "-f", "a"], "just one action"),
            (&["-u", "-", "b"], "-u needs an archive"),
            (&["-m", "-", "b"], "-m with the output"),
            (&["-@", "a", "-"], "both read the input"),
            (&["-Zfoo", "a", "b"], "unknown compression method: foo"),
            (&["-r", "a"], "nothing to select from"),
        ] {
            let e = parsed(args).unwrap_err();
            assert!(e.message.contains(want), "{args:?}: {}", e.message);
            assert_eq!(e.code, Some(16));
        }
    }
}
