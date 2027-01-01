//! gzip's options (`gzip.c`, `main`), replayed in the order they were typed, with those of
//! the `GZIP` variable before them.

use super::names::MAX_SUFFIX;
use super::{PROG, Program};
use crate::opts::{Given, Name, replay};
use gvnix_applet_api::getopt::OptTable;
use gvnix_applet_api::prelude::*;

/// What is printed instead of a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Show {
    /// `gzip`'s help.
    Help,
    /// The help of `gunzip` or `zcat`.
    OwnHelp,
    Version,
}

#[derive(Clone, Debug)]
pub struct GzipArgs {
    pub show: Option<Show>,
    pub to_stdout: bool,
    pub decompress: bool,
    pub force: u8,
    pub keep: bool,
    pub list: bool,
    pub test: bool,
    /// Neither store nor restore the name (`-n`; the default when unpacking).
    pub no_name: bool,
    /// The same for the time.
    pub no_time: bool,
    pub quiet: bool,
    pub verbose: u8,
    pub recursive: bool,
    pub synchronous: bool,
    pub suffix: OsString,
    pub level: u8,
    pub operands: Vec<OsString>,
    /// Lines for stderr before the work starts.
    pub warnings: Vec<String>,
    pub stdin_tty: bool,
    pub stdout_tty: bool,
    pub tz: Tz,
}

fn flag(
    id: &'static str,
    short: Option<char>,
    long: Option<&'static str>,
    help: &'static str,
) -> Arg {
    let mut a = Arg::new(id).action(ArgAction::Count).help(help);
    if let Some(c) = short {
        a = a.short(c);
    }
    if let Some(l) = long {
        a = a.long(l);
    }
    a
}

/// The options, in the order of gzip's `longopts`.
pub fn command(p: &Program) -> clap::Command {
    let value = |id: &'static str, short, name: &'static str, help: &'static str| {
        Arg::new(id)
            .short(short)
            .long(id)
            .value_name(name)
            .action(ArgAction::Append)
            .allow_hyphen_values(true)
            .value_parser(value_parser!(OsString))
            .help(help)
    };
    let mut c = clap::Command::new(p.name)
        .about(match (p.decompress, p.to_stdout) {
            (false, _) => "Compress or uncompress FILEs (by default, compress FILES in-place).",
            (_, false) => "Uncompress FILEs (by default, in-place).",
            _ => "Uncompress FILEs to standard output.",
        })
        .disable_help_flag(true)
        .disable_version_flag(true)
        .infer_long_args(true)
        .arg(flag("ascii", Some('a'), Some("ascii"), "ignored on this system").hide(true))
        .arg(
            flag(
                "stdout",
                Some('c'),
                Some("to-stdout"),
                "write on standard output, keep original files unchanged",
            )
            .visible_alias("stdout"),
        )
        .arg(
            flag("decompress", Some('d'), Some("decompress"), "decompress")
                .visible_alias("uncompress"),
        )
        .arg(flag(
            "force",
            Some('f'),
            Some("force"),
            "force overwrite of output file and compress links",
        ))
        .arg(flag("help", Some('h'), Some("help"), "give this help").visible_short_alias('H'))
        .arg(flag(
            "keep",
            Some('k'),
            Some("keep"),
            "keep (don't delete) input files",
        ))
        .arg(flag(
            "list",
            Some('l'),
            Some("list"),
            "list compressed file contents",
        ))
        .arg(flag(
            "license",
            Some('L'),
            Some("license"),
            "display software license",
        ))
        .arg(flag(
            "no-name",
            Some('n'),
            Some("no-name"),
            "do not save or restore the original name and timestamp",
        ))
        .arg(flag(
            "name",
            Some('N'),
            Some("name"),
            "save or restore the original name and timestamp",
        ))
        .arg(
            flag("quiet", Some('q'), Some("quiet"), "suppress all warnings")
                .visible_alias("silent"),
        )
        .arg(flag(
            "synchronous",
            None,
            Some("synchronous"),
            "synchronous output (safer if system crashes, but slower)",
        ))
        .arg(flag(
            "recursive",
            Some('r'),
            Some("recursive"),
            "operate recursively on directories",
        ))
        .arg(value(
            "suffix",
            'S',
            "SUF",
            "use suffix SUF on compressed files",
        ))
        .arg(flag(
            "test",
            Some('t'),
            Some("test"),
            "test compressed file integrity",
        ))
        .arg(flag("verbose", Some('v'), Some("verbose"), "verbose mode"))
        .arg(flag(
            "version",
            Some('V'),
            Some("version"),
            "display version number",
        ))
        .arg(flag("1", Some('1'), Some("fast"), "compress faster"))
        .arg(flag("9", Some('9'), Some("best"), "compress better"))
        .arg(flag("lzw", Some('Z'), Some("lzw"), "not supported").hide(true))
        .arg(value("bits", 'b', "BITS", "ignored").hide(true))
        .arg(flag(
            "rsyncable",
            None,
            Some("rsyncable"),
            "make rsync-friendly archive (not supported by gvnix yet)",
        ))
        .arg(
            flag(
                "m",
                Some('m'),
                None,
                "do not save or restore the original modification time",
            )
            .hide(true),
        )
        .arg(
            flag(
                "M",
                Some('M'),
                None,
                "save or restore the original modification time",
            )
            .hide(true),
        );
    for (id, n) in [
        ("2", '2'),
        ("3", '3'),
        ("4", '4'),
        ("5", '5'),
        ("6", '6'),
        ("7", '7'),
        ("8", '8'),
    ] {
        c = c.arg(flag(id, Some(n), None, "compression level").hide(true));
    }
    c.arg(
        Arg::new("file")
            .num_args(0..)
            .action(ArgAction::Append)
            .value_parser(value_parser!(OsString))
            .value_hint(clap::ValueHint::FilePath),
    )
}

/// The line after an option error.
pub fn usage_hint() -> String {
    format!("Try `{PROG} --help' for more information.\n")
}

/// The letter of a long option; `s` and `R` stand for those that have none.
fn letter(n: &Name) -> char {
    match n {
        Name::Short(c) => *c,
        Name::Long(l) => match l.as_str() {
            "ascii" => 'a',
            "to-stdout" | "stdout" => 'c',
            "decompress" | "uncompress" => 'd',
            "force" => 'f',
            "help" => 'h',
            "keep" => 'k',
            "list" => 'l',
            "license" => 'L',
            "no-name" => 'n',
            "name" => 'N',
            "quiet" | "silent" => 'q',
            "synchronous" => 's',
            "recursive" => 'r',
            "suffix" => 'S',
            "test" => 't',
            "verbose" => 'v',
            "version" => 'V',
            "fast" => '1',
            "best" => '9',
            "lzw" => 'Z',
            "bits" => 'b',
            "rsyncable" => 'R',
            _ => '?',
        },
    }
}

/// A mistake in the options. The name in front is gzip's whichever command was typed: the
/// original `gunzip` and `zcat` are scripts that run gzip.
fn usage(message: impl std::fmt::Display) -> UsageError {
    UsageError::raw(format!("{PROG}: {message}\n{}", usage_hint()), 1)
}

/// The state of gzip's option loop.
struct Loop {
    a: GzipArgs,
    no_name: Option<bool>,
    no_time: Option<bool>,
    ascii: bool,
}

impl Loop {
    /// One option; `Ok(true)` ends the loop (`--help`, `--version`).
    fn take(&mut self, (name, value): &Given) -> Result<bool, UsageError> {
        let a = &mut self.a;
        match letter(name) {
            'a' => self.ascii = true,
            'b' => {
                let v = value.as_deref().unwrap_or_default().as_encoded_bytes();
                if !v.iter().all(u8::is_ascii_digit) {
                    return Err(usage("-b operand is not an integer"));
                }
            }
            'c' => a.to_stdout = true,
            'd' => a.decompress = true,
            'f' => a.force = a.force.saturating_add(1),
            'h' | 'H' => {
                a.show = Some(Show::Help);
                return Ok(true);
            }
            'k' => a.keep = true,
            'l' => (a.list, a.decompress, a.test, a.to_stdout) = (true, true, true, true),
            'L' | 'V' => {
                a.show = Some(Show::Version);
                return Ok(true);
            }
            'm' => self.no_time = Some(true),
            'M' => self.no_time = Some(false),
            'n' => (self.no_name, self.no_time) = (Some(true), Some(true)),
            'N' => (self.no_name, self.no_time) = (Some(false), Some(false)),
            'q' => (a.quiet, a.verbose) = (true, 0),
            'r' => a.recursive = true,
            'R' => return Err(UsageError::unsupported("--rsyncable")),
            's' => a.synchronous = true,
            'S' => a.suffix = value.clone().unwrap_or_default(),
            't' => (a.test, a.decompress, a.to_stdout) = (true, true, true),
            'v' => (a.verbose, a.quiet) = (a.verbose.saturating_add(1), false),
            'Z' => return Err(usage("-Z not supported in this version")),
            c @ '1'..='9' => a.level = c as u8 - b'0',
            c => return Err(usage(format!("invalid option -- '{c}'"))),
        }
        Ok(false)
    }

    /// The options of the `GZIP` variable: only those that do not change what is done.
    fn environment(&mut self, words: &[OsString], table: &OptTable) -> Result<(), UsageError> {
        let r = replay(words, table);
        for g in &r.options {
            if !matches!(letter(&g.0), 'n' | 'N' | 'q' | 'v' | 'R' | '1'..='9') {
                let shown = match &g.0 {
                    Name::Short(c) => format!("-{c}"),
                    Name::Long(l) => format!("--{l}"),
                };
                return Err(usage(format!(
                    "{shown}: option not valid in GZIP environment variable"
                )));
            }
            self.take(g)?;
        }
        if let Some(e) = r.error {
            return Err(usage(e));
        }
        if r.dashes {
            return Err(usage("--: option not valid in GZIP environment variable"));
        }
        if let Some(o) = r.operands.first() {
            return Err(usage(format!(
                "{}: non-option in GZIP environment variable",
                o.display()
            )));
        }
        if !words.is_empty() && !self.a.quiet {
            self.a.warnings.push(
                "warning: GZIP environment variable is deprecated; use an alias or script".into(),
            );
        }
        Ok(())
    }
}

pub fn parse(p: &Program, c: &ParseCtx) -> Result<GzipArgs, UsageError> {
    let mut l = Loop {
        a: GzipArgs {
            show: None,
            to_stdout: p.to_stdout,
            decompress: p.decompress,
            force: 0,
            keep: false,
            list: false,
            test: false,
            no_name: false,
            no_time: false,
            quiet: false,
            verbose: 0,
            recursive: false,
            synchronous: false,
            suffix: ".gz".into(),
            level: 6,
            operands: Vec::new(),
            warnings: Vec::new(),
            stdin_tty: c.stdin_tty,
            stdout_tty: c.stdout_tty,
            tz: c.tz(),
        },
        no_name: None,
        no_time: None,
        ascii: false,
    };
    // `gunzip --help` is the script's own; after another option it is gzip's
    let first = c.args.first().filter(|_| p.name != PROG);
    if first.is_some_and(|a| a == "--help") {
        l.a.show = Some(Show::OwnHelp);
        return Ok(l.a);
    }
    let table = OptTable::new(&command(p));
    if let Some(v) = c.env.get(OsStr::new("GZIP")) {
        let words: Vec<OsString> = v
            .as_encoded_bytes()
            .split(|b| matches!(b, b' ' | b'\t'))
            .filter(|w| !w.is_empty())
            .map(crate::opts::os_from_bytes)
            .collect();
        l.environment(&words, &table)?;
    }
    let r = replay(&c.args, &table);
    for g in &r.options {
        if l.take(g)? {
            return Ok(l.a);
        }
    }
    if let Some(e) = r.error {
        return Err(usage(e));
    }
    let mut a = l.a;
    a.operands = r.operands;
    a.no_time = l.no_time.unwrap_or(a.decompress);
    a.no_name = l.no_name.unwrap_or(a.decompress);
    if l.ascii && !a.quiet {
        a.warnings
            .push("option --ascii ignored on this system".into());
    }
    if a.suffix.is_empty() || a.suffix.len() > MAX_SUFFIX {
        let mut text = String::new();
        for w in &a.warnings {
            text.push_str(&format!("{PROG}: {w}\n"));
        }
        text.push_str(&format!(
            "{PROG}: invalid suffix '{}'\n",
            a.suffix.display()
        ));
        return Err(UsageError::raw(text, 1));
    }
    Ok(a)
}

/// `gzip --help`, gzip 1.12's.
pub const GZIP_HELP: &str = "\
Usage: gzip [OPTION]... [FILE]...
Compress or uncompress FILEs (by default, compress FILES in-place).

Mandatory arguments to long options are mandatory for short options too.

  -c, --stdout      write on standard output, keep original files unchanged
  -d, --decompress  decompress
  -f, --force       force overwrite of output file and compress links
  -h, --help        give this help
  -k, --keep        keep (don't delete) input files
  -l, --list        list compressed file contents
  -L, --license     display software license
  -n, --no-name     do not save or restore the original name and timestamp
  -N, --name        save or restore the original name and timestamp
  -q, --quiet       suppress all warnings
  -r, --recursive   operate recursively on directories
      --rsyncable   make rsync-friendly archive
  -S, --suffix=SUF  use suffix SUF on compressed files
      --synchronous synchronous output (safer if system crashes, but slower)
  -t, --test        test compressed file integrity
  -v, --verbose     verbose mode
  -V, --version     display version number
  -1, --fast        compress faster
  -9, --best        compress better

With no FILE, or when FILE is -, read standard input.

Report bugs to <bug-gzip@gnu.org>.
";

#[cfg(test)]
mod tests {
    use super::*;

    const GZIP: Program = Program {
        name: "gzip",
        decompress: false,
        to_stdout: false,
        help: GZIP_HELP,
        version: String::new,
        actions: [
            "gzip.read",
            "gzip.write",
            "gzip.remove_source",
            "gzip.overwrite",
        ],
    };
    const ZCAT: Program = Program {
        name: "zcat",
        decompress: true,
        to_stdout: true,
        ..GZIP
    };

    fn go(p: &Program, args: &[&str], gzip: Option<&str>) -> Result<GzipArgs, UsageError> {
        let mut c = ParseCtx {
            args: args.iter().map(OsString::from).collect(),
            ..ParseCtx::default()
        };
        if let Some(v) = gzip {
            c.env.insert("GZIP".into(), v.into());
        }
        parse(p, &c)
    }

    #[test]
    fn the_command_is_valid() {
        for p in [GZIP, ZCAT] {
            command(&p).debug_assert();
        }
    }

    #[test]
    fn the_last_option_decides() {
        let a = go(
            &GZIP,
            &["-qv", "-9", "-3", "-S", ".a", "--suffix=.b", "f", "-k"],
            None,
        )
        .unwrap();
        assert_eq!((a.quiet, a.verbose, a.level, a.keep), (false, 1, 3, true));
        assert_eq!(
            (a.suffix.as_os_str(), &a.operands[..]),
            (OsStr::new(".b"), &["f".into()][..])
        );
        let a = go(&GZIP, &["-vvq"], None).unwrap();
        assert_eq!((a.quiet, a.verbose), (true, 0));
    }

    /// Packing stores the name and time; unpacking restores them only with `-N`.
    #[test]
    fn names_and_times() {
        let f = |p: &Program, args: &[&str]| {
            let a = go(p, args, None).unwrap();
            (a.no_name, a.no_time)
        };
        assert_eq!(f(&GZIP, &[]), (false, false));
        assert_eq!(f(&GZIP, &["-n"]), (true, true));
        assert_eq!(f(&GZIP, &["-d"]), (true, true));
        assert_eq!(f(&ZCAT, &["-N"]), (false, false));
        assert_eq!(f(&GZIP, &["-m"]), (false, true));
        assert_eq!(f(&GZIP, &["-dM"]), (true, false));
    }

    #[test]
    fn list_and_test_write_no_file() {
        for o in ["-l", "-t"] {
            let a = go(&GZIP, &[o, "f"], None).unwrap();
            assert!(a.decompress && a.test && a.to_stdout);
        }
    }

    #[test]
    fn what_is_printed() {
        let f = |p: &Program, args: &[&str]| go(p, args, None).unwrap().show;
        assert_eq!(f(&GZIP, &["-h"]), Some(Show::Help));
        assert_eq!(f(&GZIP, &["--help", "-Z"]), Some(Show::Help));
        assert_eq!(f(&ZCAT, &["--help"]), Some(Show::OwnHelp));
        assert_eq!(f(&ZCAT, &["-v", "--help"]), Some(Show::Help));
        assert_eq!(f(&GZIP, &["-L"]), Some(Show::Version));
    }

    #[test]
    fn errors() {
        // gzip's name whatever was typed, as its scripts print it
        for p in [&GZIP, &ZCAT] {
            let f = |args: &[&str]| go(p, args, None).unwrap_err();
            for (args, want) in [
                (&["-Z"][..], "-Z not supported in this version"),
                (&["-b", "x"], "-b operand is not an integer"),
            ] {
                let e = f(args);
                let text = format!("gzip: {want}\nTry `gzip --help' for more information.\n");
                assert_eq!((e.message, e.raw, e.code), (text, true, Some(1)));
            }
            let e = f(&["-S", ""]);
            assert_eq!(
                (e.message.as_str(), e.raw),
                ("gzip: invalid suffix ''\n", true)
            );
        }
        let f = |args: &[&str]| go(&GZIP, args, None).unwrap_err();
        assert!(
            f(&["--rsyncable"])
                .message
                .contains("not supported by gvnix yet")
        );
    }

    #[test]
    fn the_variable() {
        let a = go(&GZIP, &["-v"], Some(" -9  -n ")).unwrap();
        assert_eq!((a.level, a.no_name, a.warnings.len()), (9, true, 1));
        assert!(go(&GZIP, &[], Some("-q")).unwrap().warnings.is_empty());
        for (v, want) in [
            ("-c", "-c: option not valid in GZIP environment variable"),
            (
                "--keep",
                "--keep: option not valid in GZIP environment variable",
            ),
            ("foo", "foo: non-option in GZIP environment variable"),
            ("-x", "invalid option -- 'x'"),
        ] {
            let text = format!("gzip: {want}\nTry `gzip --help' for more information.\n");
            assert_eq!(go(&GZIP, &[], Some(v)).unwrap_err().message, text);
        }
    }

    #[test]
    fn actions_follow_the_options() {
        let f = |args: &[&str]| {
            let v = super::super::actions(&GZIP, &go(&GZIP, args, None).unwrap());
            v.iter()
                .map(|a| {
                    let r: Vec<String> = a
                        .resources
                        .iter()
                        .map(|r| match r {
                            Resource::Path(p) => p.display().to_string(),
                            r => format!("{r:?}"),
                        })
                        .collect();
                    format!("{} {}", &a.name[5..], r.join(","))
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(f(&[]), ["read "]);
        assert_eq!(f(&["-c", "a"]), ["read a"]);
        assert_eq!(f(&["a", "-"]), ["read a", "write a.gz", "remove_source a"]);
        assert_eq!(f(&["-dk", "a.tgz"]), ["read a.tgz", "write a.tar"]);
        assert_eq!(
            f(&["-fk", "-S.x", "a"]),
            ["read a", "write a.x", "overwrite a.x"]
        );
        assert_eq!(f(&["-l", "a.gz"]), ["read a.gz"]);
    }
}
